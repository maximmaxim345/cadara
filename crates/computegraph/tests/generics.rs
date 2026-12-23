use computegraph::{
    node, ComputationCache, ComputationOptions, ComputeGraph, InputPort, NodeFactory, NodeHandle,
    OutputPort,
};
use std::{any::TypeId, fmt::Debug};

#[derive(Debug, Clone, PartialEq)]
struct Constant<T>(T);

#[node(Constant<T: Debug + Clone + PartialEq + Send + Sync + 'static>)]
fn run(&self) -> T {
    self.0.clone()
}

#[derive(Debug, Clone, PartialEq)]
struct Chunk<T, const N: usize> {
    fill: T,
}

#[node(Chunk<T: Debug + Clone + PartialEq + Send + Sync + 'static, const N: usize> -> (chunk, rest))]
fn run(&self, items: &Vec<T>) -> ([T; N], Vec<T>) {
    let chunk = std::array::from_fn(|i| items.get(i).unwrap_or(&self.fill).clone());
    (chunk, items.iter().skip(N).cloned().collect())
}

#[test]
fn the_ports_carry_the_parameters() {
    assert_eq!(
        Constant::<String>::outputs(),
        [("output", TypeId::of::<String>())]
    );
    assert_eq!(
        Chunk::<u8, 3>::inputs(),
        [("items", TypeId::of::<Vec<u8>>())]
    );
    assert_eq!(
        Chunk::<u8, 3>::outputs(),
        [
            ("chunk", TypeId::of::<[u8; 3]>()),
            ("rest", TypeId::of::<Vec<u8>>())
        ]
    );

    let mut graph = ComputeGraph::new();
    let items = graph
        .add_node(Constant(vec!["a", "b", "c"]), "items".to_string())
        .unwrap();
    let chunk = graph
        .add_node(Chunk::<_, 2> { fill: "" }, "chunk".to_string())
        .unwrap();
    let from: OutputPort<Vec<&'static str>> = items.output();
    let to: InputPort<Vec<&'static str>> = chunk.input_items();
    graph.connect(from, to).unwrap();

    assert_eq!(graph.compute(chunk.output_chunk()).unwrap(), ["a", "b"]);
    assert_eq!(graph.compute(chunk.output_rest()).unwrap(), ["c"]);
    let handle: NodeHandle = chunk.into();
    assert_eq!(handle.node_name, "chunk");
}

/// The graph is built anew each frame, so a name can come back with another parameter.
#[test]
fn a_node_with_another_parameter_does_not_reuse_the_cache() {
    #[derive(Debug, Clone, PartialEq)]
    struct Text<T>(std::marker::PhantomData<T>);
    #[node(Text<T: Debug + Clone + PartialEq + Send + Sync + 'static>)]
    fn run(&self, value: &T) -> String {
        format!("{value:?}")
    }

    fn text<T: Debug + Clone + PartialEq + Send + Sync + 'static>(
        value: T,
        cache: &mut ComputationCache,
    ) -> String {
        let mut graph = ComputeGraph::new();
        let constant = graph
            .add_node(Constant(value), "constant".to_string())
            .unwrap();
        let text = graph
            .add_node(Text(std::marker::PhantomData), "text".to_string())
            .unwrap();
        graph
            .connect(constant.output(), text.input_value())
            .unwrap();
        graph
            .compute_with(text.output(), &ComputationOptions::default(), Some(cache))
            .unwrap()
    }

    let mut cache = ComputationCache::new();
    assert_eq!(text(1_u32, &mut cache), "1");
    assert_eq!(text(1.0_f32, &mut cache), "1.0");
    assert_eq!(text("one", &mut cache), "\"one\"");
}

#[test]
fn a_handle_is_thread_safe_whatever_its_node_holds() {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ConstantHandle<String>>();
    assert_send_sync::<ChunkHandle<u8, 3>>();
}
