mod common;
use common::*;
use computegraph::*;
use std::any::TypeId;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0} is too large")]
struct TooLarge(usize);

fn small(value: usize) -> Result<usize, TooLarge> {
    if value < 10 {
        Ok(value)
    } else {
        Err(TooLarge(value))
    }
}

/// The values a node ran with, equal to every other log.
#[derive(Debug, Clone, Default)]
struct Log(Arc<Mutex<Vec<usize>>>);

impl PartialEq for Log {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Log {
    fn add(&self, value: usize) {
        self.0.lock().unwrap().push(value);
    }

    fn take(&self) -> Vec<usize> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

/// Passes on a value below ten.
#[derive(Debug, Clone, PartialEq, Default)]
struct Small(Log);

#[node(Small -> ?)]
fn run(&self, value: &usize) -> Result<usize, TooLarge> {
    self.0.add(*value);
    small(*value)
}

/// As [`Small`], in the background.
#[derive(Debug, Clone, PartialEq, Default)]
struct SlowSmall(Log);

#[node(SlowSmall -> ?)]
fn run(&self, value: &usize) -> Background<Result<usize, TooLarge>> {
    let (value, log) = (*value, self.0.clone());
    Background::new(move || {
        log.add(value);
        small(value)
    })
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Pass(Log);

#[node(Pass)]
fn run(&self, value: &usize) -> usize {
    self.0.add(*value);
    *value
}

/// `value` through `small` into `pass`.
fn chain<N: NodeFactory + 'static>(
    value: usize,
    small: N,
    pass: &Pass,
    ports: impl Fn(&N::Handle) -> (InputPort<usize>, OutputPort<usize>),
) -> (ComputeGraph, OutputPort<usize>) {
    let mut graph = ComputeGraph::new();
    let source = graph
        .add_node(TestNodeConstant::new(value), "source".to_string())
        .unwrap();
    let small = graph.add_node(small, "small".to_string()).unwrap();
    let pass = graph.add_node(pass.clone(), "pass".to_string()).unwrap();
    let (input, output) = ports(&small);
    graph.connect(source.output(), input).unwrap();
    graph.connect(output, pass.input_value()).unwrap();
    (graph, pass.output())
}

#[track_caller]
fn assert_too_large(result: Result<usize, ComputeError>, node: &str, value: usize) {
    match result {
        Err(ComputeError::NodeFailed {
            node: failed,
            error,
        }) => {
            assert_eq!(failed.node_name, node);
            assert_eq!(error.downcast_ref::<TooLarge>(), Some(&TooLarge(value)));
        }
        result => panic!("expected {node} to fail, got {result:?}"),
    }
}

#[test]
fn a_failed_node_fails_only_the_outputs_that_need_it() {
    let pass = Pass::default();
    let (mut graph, output) = chain(12, Small::default(), &pass, |small| {
        (small.input_value(), small.output())
    });
    let other = graph
        .add_node(TestNodeConstant::new(3), "other".to_string())
        .unwrap();

    assert_too_large(graph.compute(output), "small", 12);
    assert!(
        pass.0.take().is_empty(),
        "the node behind the failed one ran"
    );
    assert_eq!(graph.compute(other.output()).unwrap(), 3);
}

#[test]
fn a_failure_is_cached_until_an_input_changes() {
    let (small, pass) = (Small::default(), Pass::default());
    let mut cache = ComputationCache::new();
    let mut compute = |value: usize| {
        let (graph, output) = chain(value, small.clone(), &pass, |small| {
            (small.input_value(), small.output())
        });
        graph.compute_with(output, &ComputationOptions::default(), Some(&mut cache))
    };
    assert_eq!(compute(1).unwrap(), 1);
    assert_too_large(compute(12), "small", 12);
    assert_too_large(compute(12), "small", 12);
    assert_eq!(small.0.take(), [1, 12]);
    assert_too_large(compute(13), "small", 13);
    assert_eq!(compute(1).unwrap(), 1);
    assert_eq!(small.0.take(), [13, 1]);
    assert_eq!(pass.0.take(), [1, 1]);
}

/// The compute ends at the failed node, so the nodes it left out still have to see the change.
#[test]
fn a_change_seen_first_by_a_failing_compute_reaches_the_other_nodes() {
    let mut graph = ComputeGraph::new();
    let small = graph.add_node(Small::default(), "small".into()).unwrap();
    let pass = graph.add_node(Pass::default(), "pass".into()).unwrap();
    let sum = graph
        .add_node(TestNodeAddition::new(), "sum".into())
        .unwrap();
    let twice = graph
        .add_node(TestNodeAddition::new(), "twice".into())
        .unwrap();
    graph.connect(small.output(), sum.input_a()).unwrap();
    graph.connect(pass.output(), sum.input_b()).unwrap();
    graph.connect(pass.output(), twice.input_a()).unwrap();
    graph.connect(pass.output(), twice.input_b()).unwrap();

    let mut cache = ComputationCache::new();
    let mut compute = |value: usize, output: OutputPort<usize>| {
        let mut context = ComputationContext::new();
        context.set_fallback_cached(value);
        let options = ComputationOptions {
            context: Some(&context),
        };
        graph.compute_with(output, &options, Some(&mut cache))
    };
    assert_eq!(compute(1, sum.output()).unwrap(), 2);
    assert_too_large(compute(12, sum.output()), "small", 12);
    assert_eq!(compute(12, twice.output()).unwrap(), 24);
}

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

fn compute_spawning(
    (graph, output): (ComputeGraph, OutputPort<usize>),
    queue: &Arc<Queue>,
    cache: &mut ComputationCache,
) -> Result<usize, ComputeError> {
    let mut context = ComputationContext::new();
    context.set_spawner(Arc::clone(queue) as Arc<dyn Spawn>);
    let options = ComputationOptions {
        context: Some(&context),
    };
    graph.compute_with(output, &options, Some(cache))
}

#[test]
fn failed_work_keeps_failing_until_newer_work_lands() {
    let (small, pass) = (SlowSmall::default(), Pass::default());
    let (queue, mut cache) = (Arc::new(Queue::default()), ComputationCache::new());
    let mut compute = |value: usize| {
        let chain = chain(value, small.clone(), &pass, |small| {
            (small.input_value(), small.output())
        });
        let result = compute_spawning(chain, &queue, &mut cache);
        (result, cache.pending())
    };

    let (result, _) = compute(1);
    assert_eq!(result.unwrap(), 1);
    let (result, pending) = compute(12);
    assert_eq!(result.unwrap(), 1, "the last output stands in");
    assert!(pending);
    queue.run_all();
    for _ in 0..2 {
        let (result, pending) = compute(12);
        assert_too_large(result, "small", 12);
        assert!(!pending, "failed work is not started again");
    }

    let (result, pending) = compute(2);
    assert_too_large(result, "small", 12);
    assert!(pending);
    queue.run_all();
    let (result, pending) = compute(2);
    assert_eq!(result.unwrap(), 2);
    assert!(!pending);
    assert_eq!(small.0.take(), [1, 12, 2]);
}

/// No failure stands in for a requested output, as no last output does.
#[test]
fn a_requested_output_recovers_at_once() {
    let (queue, mut cache) = (Arc::new(Queue::default()), ComputationCache::new());
    let mut compute = |value: usize| {
        let (graph, _) = chain(value, SlowSmall::default(), &Pass::default(), |small| {
            (small.input_value(), small.output())
        });
        let small = NodeHandle {
            node_name: "small".to_string(),
        };
        let output = small.to_output_port("output").to_typed();
        compute_spawning((graph, output), &queue, &mut cache)
    };
    assert_too_large(compute(12), "small", 12);
    assert_eq!(compute(1).unwrap(), 1);
}

/// Fails before it starts work for a value of ten or more.
#[derive(Debug, Clone, PartialEq)]
struct SmallThenSlow;

#[node(SmallThenSlow -> ?)]
fn run(&self, value: &usize) -> Result<Background<usize>, TooLarge> {
    let value = small(*value)?;
    Ok(Background::new(move || value))
}

#[test]
fn work_older_than_a_failure_does_not_replace_it() {
    let pass = Pass::default();
    let (queue, mut cache) = (Arc::new(Queue::default()), ComputationCache::new());
    let mut compute = |value: usize| {
        let chain = chain(value, SmallThenSlow, &pass, |small| {
            (small.input_value(), small.output())
        });
        compute_spawning(chain, &queue, &mut cache)
    };
    assert_eq!(compute(1).unwrap(), 1);
    assert_eq!(compute(2).unwrap(), 1);
    assert_too_large(compute(12), "small", 12);
    queue.run_all();
    assert_too_large(compute(12), "small", 12);
}

#[test]
fn work_that_lands_beside_a_failed_node_is_no_longer_pending() {
    let graph = |value: usize| {
        let mut graph = ComputeGraph::new();
        let source = graph
            .add_node(TestNodeConstant::new(value), "source".into())
            .unwrap();
        let small = graph.add_node(Small::default(), "small".into()).unwrap();
        let slow = graph.add_node(SlowSmall::default(), "slow".into()).unwrap();
        let sum = graph
            .add_node(TestNodeAddition::new(), "sum".into())
            .unwrap();
        // `slow` runs last but one, since it also waits for `half`.
        let half = graph.add_node(Half, "half".into()).unwrap();
        graph.connect(source.output(), small.input_value()).unwrap();
        graph.connect(source.output(), half.input_value()).unwrap();
        graph.connect(half.output(), slow.input_value()).unwrap();
        graph.connect(small.output(), sum.input_a()).unwrap();
        graph.connect(slow.output(), sum.input_b()).unwrap();
        (graph, sum.output())
    };
    let (queue, mut cache) = (Arc::new(Queue::default()), ComputationCache::new());
    assert_eq!(
        compute_spawning(graph(2), &queue, &mut cache).unwrap(),
        2 + 1
    );
    assert_eq!(
        compute_spawning(graph(8), &queue, &mut cache).unwrap(),
        8 + 1
    );
    assert!(cache.pending());
    queue.run_all();
    assert_too_large(compute_spawning(graph(12), &queue, &mut cache), "small", 12);
    assert!(!cache.pending());
}

#[derive(Debug, Clone, PartialEq)]
struct Half;

#[node(Half)]
fn run(&self, value: &usize) -> usize {
    value / 2
}

#[test]
fn the_ports_have_the_types_of_the_ok_value() {
    #[derive(Debug, Clone, PartialEq)]
    struct Named;
    #[node(Named -> ?!opaque)]
    fn run(&self) -> Result<fn() -> u8, String> {
        Err("no function".to_string())
    }
    assert_eq!(Named::outputs(), [("opaque", TypeId::of::<fn() -> u8>())]);
    let error = ExecutableNode::run(&Named, &[]).unwrap_err();
    assert_eq!(error.to_string(), "no function");

    #[derive(Debug, Clone, PartialEq)]
    struct Two;
    #[node(Two -> ?(number, text))]
    fn run(&self) -> anyhow::Result<(u8, String)> {
        Ok((1, "one".to_string()))
    }
    assert_eq!(
        Two::outputs(),
        [
            ("number", TypeId::of::<u8>()),
            ("text", TypeId::of::<String>())
        ]
    );
    assert_eq!(ExecutableNode::run(&Two, &[]).unwrap().len(), 2);

    #[derive(Debug, Clone, PartialEq)]
    struct SlowPair;
    #[node(SlowPair -> ?pair)]
    fn run(&self) -> Background<Result<(u8, u8), String>> {
        Background::new(|| Ok((1, 2)))
    }
    assert_eq!(SlowPair::outputs(), [("pair", TypeId::of::<(u8, u8)>())]);

    #[derive(Debug, Clone, PartialEq)]
    struct ResultAsValue;
    #[node(ResultAsValue)]
    fn run(&self) -> Result<u8, String> {
        Err("a value".to_string())
    }
    assert_eq!(
        ResultAsValue::outputs(),
        [("output", TypeId::of::<Result<u8, String>>())]
    );
    let mut graph = ComputeGraph::new();
    let node = graph.add_node(ResultAsValue, "node".into()).unwrap();
    assert_eq!(
        graph.compute(node.output()).unwrap(),
        Err("a value".to_string())
    );
}
