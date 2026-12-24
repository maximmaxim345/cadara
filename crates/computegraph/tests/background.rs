mod common;
use common::*;
use computegraph::*;
use std::sync::{Arc, Mutex};

/// Holds spawned work until the test runs it.
#[derive(Default)]
struct Queue(Mutex<Vec<Box<dyn FnOnce() + Send>>>);

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

impl Spawn for Queue {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
        self.0.lock().unwrap().push(work);
    }
}

impl Queue {
    fn run_all(&self) {
        let work = std::mem::take(&mut *self.0.lock().unwrap());
        for work in work {
            work();
        }
    }
}

/// Multiplies by ten in the background, noting every value it was run for.
#[derive(Debug, Clone)]
struct Slow(Arc<Mutex<Vec<usize>>>);

impl PartialEq for Slow {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[node(Slow)]
fn run(&self, value: &usize) -> Background<usize> {
    let (value, ran) = (*value, Arc::clone(&self.0));
    Background::new(move || {
        ran.lock().unwrap().push(value);
        value * 10
    })
}

#[derive(Debug, Clone, PartialEq)]
struct Panics;

#[node(Panics)]
fn run(&self, value: &usize) -> Background<usize> {
    let value = *value;
    Background::new(move || {
        assert!(value < 2, "too large");
        value
    })
}

/// `value` through the slow node into an addition of one.
fn graph(value: usize, slow: &Slow) -> (ComputeGraph, OutputPort<usize>) {
    let mut graph = ComputeGraph::new();
    let source = graph
        .add_node(TestNodeConstant::new(value), "source".to_string())
        .unwrap();
    let one = graph
        .add_node(TestNodeConstant::new(1), "one".to_string())
        .unwrap();
    let slow = graph.add_node(slow.clone(), "slow".to_string()).unwrap();
    let sum = graph
        .add_node(TestNodeAddition::new(), "sum".to_string())
        .unwrap();
    graph.connect(source.output(), slow.input_value()).unwrap();
    graph.connect(slow.output(), sum.input_a()).unwrap();
    graph.connect(one.output(), sum.input_b()).unwrap();
    (graph, sum.output())
}

fn compute(value: usize, slow: &Slow, queue: &Arc<Queue>, cache: &mut ComputationCache) -> usize {
    let (graph, output) = graph(value, slow);
    let mut context = ComputationContext::new();
    context.set_spawner(Arc::clone(queue) as Arc<dyn Spawn>);
    graph
        .compute_with(
            output,
            &ComputationOptions {
                context: Some(&context),
            },
            Some(cache),
        )
        .unwrap()
}

#[test]
fn dependents_read_the_last_output_until_the_work_lands() {
    let (slow, queue, mut cache) = (
        Slow(Arc::default()),
        Arc::new(Queue::default()),
        ComputationCache::new(),
    );
    assert_eq!(compute(1, &slow, &queue, &mut cache), 11);
    assert!(!cache.pending());

    assert_eq!(compute(2, &slow, &queue, &mut cache), 11);
    assert!(cache.pending());
    queue.run_all();
    assert_eq!(compute(2, &slow, &queue, &mut cache), 21);
    assert!(!cache.pending());
}

/// Multiplies by ten in the background, zero until the first work lands.
#[derive(Debug, Clone, PartialEq)]
struct ZeroFirst;

#[node(ZeroFirst)]
fn run(&self, value: &usize) -> Background<usize> {
    let value = *value;
    Background::new(move || value * 10).or(0)
}

#[test]
fn a_stand_in_shows_until_the_first_work_lands() {
    let queue = Arc::new(Queue::default());
    let mut graph = ComputeGraph::new();
    let source = graph
        .add_node(TestNodeConstant::new(3), "source".to_string())
        .unwrap();
    let slow = graph.add_node(ZeroFirst, "slow".to_string()).unwrap();
    let sum = graph
        .add_node(TestNodeAddition::new(), "sum".to_string())
        .unwrap();
    graph.connect(source.output(), slow.input_value()).unwrap();
    graph.connect(slow.output(), sum.input_a()).unwrap();
    graph.connect(source.output(), sum.input_b()).unwrap();
    let mut spawns = ComputationContext::new();
    spawns.set_spawner(Arc::clone(&queue) as Arc<dyn Spawn>);
    let compute = |output: OutputPort<usize>,
                   context: Option<&ComputationContext>,
                   cache: Option<&mut ComputationCache>| {
        let options = ComputationOptions { context };
        graph.compute_with(output, &options, cache).unwrap()
    };

    let mut cache = ComputationCache::new();
    assert_eq!(compute(sum.output(), Some(&spawns), Some(&mut cache)), 3);
    assert!(cache.pending());
    queue.run_all();
    assert_eq!(compute(sum.output(), Some(&spawns), Some(&mut cache)), 33);
    assert!(!cache.pending());

    // Nothing takes a landing here, so the work runs at once.
    let mut fresh = ComputationCache::new();
    assert_eq!(compute(slow.output(), Some(&spawns), Some(&mut fresh)), 30);
    assert_eq!(compute(sum.output(), Some(&spawns), None), 33);
    let mut fresh = ComputationCache::new();
    assert_eq!(compute(sum.output(), None, Some(&mut fresh)), 33);
}

#[test]
fn work_waiting_for_a_newer_state_never_runs() {
    let (slow, queue, mut cache) = (
        Slow(Arc::default()),
        Arc::new(Queue::default()),
        ComputationCache::new(),
    );
    compute(1, &slow, &queue, &mut cache);
    compute(2, &slow, &queue, &mut cache);
    compute(3, &slow, &queue, &mut cache);
    assert_eq!(compute(4, &slow, &queue, &mut cache), 11);

    queue.run_all();
    assert_eq!(compute(4, &slow, &queue, &mut cache), 21);
    assert!(cache.pending());
    queue.run_all();
    assert_eq!(compute(4, &slow, &queue, &mut cache), 41);
    assert_eq!(*slow.0.lock().unwrap(), [1, 2, 4]);
}

#[test]
fn without_a_spawner_the_work_runs_where_the_graph_computes() {
    let slow = Slow(Arc::default());
    let mut cache = ComputationCache::new();
    for value in [1, 2] {
        let (graph, output) = graph(value, &slow);
        let result = graph
            .compute_with(output, &ComputationOptions::default(), Some(&mut cache))
            .unwrap();
        assert_eq!(result, value * 10 + 1);
    }
    assert!(!cache.pending());
}

#[test]
fn a_panic_in_the_work_reaches_the_thread_computing_the_graph() {
    let queue = Arc::new(Queue::default());
    let mut cache = ComputationCache::new();
    let mut context = ComputationContext::new();
    context.set_spawner(Arc::clone(&queue) as Arc<dyn Spawn>);
    let mut compute = |value: usize| {
        let mut graph = ComputeGraph::new();
        let source = graph
            .add_node(TestNodeConstant::new(value), "source".to_string())
            .unwrap();
        let panics = graph.add_node(Panics, "panics".to_string()).unwrap();
        let sum = graph
            .add_node(TestNodeAddition::new(), "sum".to_string())
            .unwrap();
        graph
            .connect(source.output(), panics.input_value())
            .unwrap();
        graph.connect(panics.output(), sum.input_a()).unwrap();
        graph.connect(source.output(), sum.input_b()).unwrap();
        let options = ComputationOptions {
            context: Some(&context),
        };
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            graph.compute_with(sum.output(), &options, Some(&mut cache))
        }))
        .is_err()
    };
    assert!(!compute(1));
    assert!(!compute(5));
    queue.run_all();
    assert!(compute(5));
}

#[test]
fn a_landing_taken_by_another_output_reaches_this_one() {
    let (slow, queue, mut cache) = (
        Slow(Arc::default()),
        Arc::new(Queue::default()),
        ComputationCache::new(),
    );
    let mut compute = |value: usize, render: bool| {
        let mut graph = ComputeGraph::new();
        let source = graph
            .add_node(TestNodeConstant::new(value), "source".to_string())
            .unwrap();
        let one = graph
            .add_node(TestNodeConstant::new(1), "one".to_string())
            .unwrap();
        let slow = graph.add_node(slow.clone(), "slow".to_string()).unwrap();
        let bounds = graph
            .add_node(TestNodeAddition::new(), "bounds".to_string())
            .unwrap();
        let update = graph
            .add_node(TestNodeAddition::new(), "update".to_string())
            .unwrap();
        let draw = graph
            .add_node(TestNodeAddition::new(), "draw".to_string())
            .unwrap();
        graph.connect(source.output(), slow.input_value()).unwrap();
        graph.connect(slow.output(), bounds.input_a()).unwrap();
        graph.connect(one.output(), bounds.input_b()).unwrap();
        graph.connect(bounds.output(), update.input_a()).unwrap();
        graph.connect(one.output(), update.input_b()).unwrap();
        graph.connect(slow.output(), draw.input_a()).unwrap();
        graph.connect(one.output(), draw.input_b()).unwrap();
        let mut context = ComputationContext::new();
        context.set_spawner(Arc::clone(&queue) as Arc<dyn Spawn>);
        let output = if render {
            draw.output()
        } else {
            update.output()
        };
        graph
            .compute_with(
                output,
                &ComputationOptions {
                    context: Some(&context),
                },
                Some(&mut cache),
            )
            .unwrap()
    };
    assert_eq!(compute(1, false), 12);
    assert_eq!(compute(2, false), 12);
    queue.run_all();
    assert_eq!(compute(2, true), 21);
    assert_eq!(compute(2, false), 22);
}

#[test]
fn the_wait_counts_from_the_start_of_the_work_under_way() {
    let (slow, queue, mut cache) = (
        Slow(Arc::default()),
        Arc::new(Queue::default()),
        ComputationCache::new(),
    );
    compute(1, &slow, &queue, &mut cache);
    assert_eq!(cache.pending_since(), None);

    compute(2, &slow, &queue, &mut cache);
    let first = cache.pending_since().expect("the work for 2 runs");
    std::thread::sleep(std::time::Duration::from_millis(2));
    compute(3, &slow, &queue, &mut cache);
    assert_eq!(cache.pending_since(), Some(first), "3 waits for 2");

    queue.run_all();
    compute(3, &slow, &queue, &mut cache);
    let second = cache.pending_since().expect("the work for 3 runs");
    assert!(second > first, "the work for 3 started once 2 landed");

    queue.run_all();
    compute(3, &slow, &queue, &mut cache);
    assert_eq!(cache.pending_since(), None);
}

#[test]
fn a_background_node_returning_with_another_type_is_taken_as_new() {
    #[derive(Debug, Clone, PartialEq)]
    struct Word;
    #[node(Word)]
    fn run(&self) -> Background<String> {
        Background::new(|| "word".to_string())
    }
    #[derive(Debug, Clone, PartialEq)]
    struct Length;
    #[node(Length)]
    fn run(&self, text: &String) -> usize {
        text.len()
    }

    for (value, landed) in [(1, false), (2, false), (2, true)] {
        let (slow, queue, mut cache) = (
            Slow(Arc::default()),
            Arc::new(Queue::default()),
            ComputationCache::new(),
        );
        compute(1, &slow, &queue, &mut cache);
        compute(value, &slow, &queue, &mut cache);
        if landed {
            queue.run_all();
        }

        let mut graph = ComputeGraph::new();
        let word = graph.add_node(Word, "slow".to_string()).unwrap();
        let length = graph.add_node(Length, "length".to_string()).unwrap();
        let show = graph
            .add_node(TestNodeNumToString::new(), "show".to_string())
            .unwrap();
        graph.connect(word.output(), length.input_text()).unwrap();
        graph.connect(length.output(), show.input()).unwrap();
        let mut context = ComputationContext::new();
        context.set_spawner(Arc::clone(&queue) as Arc<dyn Spawn>);
        let options = ComputationOptions {
            context: Some(&context),
        };
        let mut show = || graph.compute_with(show.output(), &options, Some(&mut cache));
        assert_eq!(show().unwrap(), "4");
        queue.run_all();
        assert_eq!(show().unwrap(), "4");
        assert!(!cache.pending(), "a new node has no output to stand in");
    }
}
