use computegraph::node;

pub struct ByValue;
#[node(ByValue)]
fn run(&self, value: usize) -> usize {
    value
}

pub struct Mutable;
#[node(Mutable)]
fn run(&self, value: &mut usize) -> usize {
    *value
}

pub struct NamedLifetime;
#[node(NamedLifetime)]
fn run(&self, value: &'static usize) -> usize {
    *value
}

pub struct Pattern;
#[node(Pattern)]
fn run(&self, (a, b): &(usize, usize)) -> usize {
    a + b
}

pub struct SameName;
#[node(SameName)]
fn run(&self, value: &usize, _value: &usize) -> usize {
    *value
}

fn main() {}
