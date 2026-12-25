use computegraph::node;

pub struct NoResult;
#[node(NoResult -> ?)]
fn run(&self) -> usize {
    1
}

pub struct NothingReturned;
#[node(NothingReturned -> ?)]
fn run(&self) {}

pub struct InfallibleWork;
#[node(InfallibleWork -> ?)]
fn run(&self) -> computegraph::Background<usize> {
    computegraph::Background::new(|| 1)
}

pub struct Alias;
#[node(Alias -> ?)]
fn run(&self) -> std::fmt::Result {
    Ok(())
}

pub struct UnnamedTuple;
#[node(UnnamedTuple -> ?)]
fn run(&self) -> Result<(usize, usize), String> {
    Ok((1, 2))
}

fn main() {}
