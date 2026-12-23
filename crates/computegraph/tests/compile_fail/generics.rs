use computegraph::node;

pub struct Borrowing<'a>(&'a str);
#[node(Borrowing<'a>)]
fn run(&self) -> usize {
    self.0.len()
}

pub struct GenericRun;
#[node(GenericRun)]
fn run<T: Clone>(&self, value: &T) -> T {
    value.clone()
}

fn main() {}
