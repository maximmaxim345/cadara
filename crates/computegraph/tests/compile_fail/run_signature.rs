use computegraph::node;

pub struct Misnamed;
#[node(Misnamed)]
fn compute(&self) -> usize {
    1
}

pub struct NoReceiver;
#[node(NoReceiver)]
fn run(value: &usize) -> usize {
    *value
}

pub struct ByValue;
#[node(ByValue)]
fn run(self) -> usize {
    1
}

pub struct Mutable;
#[node(Mutable)]
fn run(&mut self) -> usize {
    1
}

pub struct NamedLifetime;
#[node(NamedLifetime)]
fn run(&'static self) -> usize {
    1
}

fn main() {}
