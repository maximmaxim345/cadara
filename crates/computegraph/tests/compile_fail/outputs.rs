use computegraph::node;

pub struct NothingToName;
#[node(NothingToName -> value)]
fn run(&self) {}

pub struct OneTuple;
#[node(OneTuple)]
fn run(&self) -> (usize,) {
    (1,)
}

pub struct Unnamed;
#[node(Unnamed)]
fn run(&self) -> (usize, usize) {
    (1, 2)
}

pub struct SameName;
#[node(SameName -> (value, value))]
fn run(&self) -> (usize, usize) {
    (1, 2)
}

pub struct TooFewNames;
#[node(TooFewNames -> (value))]
fn run(&self) -> (usize, usize) {
    (1, 2)
}

pub struct NamesForOneValue;
#[node(NamesForOneValue -> (a, b))]
fn run(&self) -> usize {
    1
}

fn main() {}
