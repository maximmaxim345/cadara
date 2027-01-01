//! The values of a parameter table, each worked out once.

use super::{names_in, parse, tokens, ExpressionError, Parameter, Quantity, Token};
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

type Outcome = Result<Quantity, ExpressionError>;

/// The values of a table of parameters, each worked out when first read and then kept.
///
/// ```
/// use modeling_module::expression::{Expression, Parameter, Units, Values};
/// use modeling_module::number::Unit;
///
/// let parameters = [Parameter::new("width", "40 mm")];
/// let values = Values::new(&parameters);
/// let half = Expression::new("width / 2", Units::default());
/// assert_eq!(half.evaluate_with(Unit::Millimeter, &values), Ok(20.0));
/// ```
#[derive(Debug)]
pub struct Values<'a> {
    parameters: &'a [Parameter],
    /// Where the first parameter of each name is.
    index: OnceCell<HashMap<&'a str, usize>>,
    known: RefCell<HashMap<usize, Outcome>>,
}

/// A parameter waiting for the ones its text reads.
struct Open<'a> {
    at: usize,
    parameter: &'a Parameter,
    tokens: Result<Vec<(Token, Range<usize>)>, ExpressionError>,
    /// The parameters still to look at, in the order the text reads them.
    reads: std::vec::IntoIter<usize>,
}

impl<'a> Values<'a> {
    #[must_use]
    pub fn new(parameters: &'a [Parameter]) -> Self {
        Self {
            parameters,
            index: OnceCell::new(),
            known: RefCell::new(HashMap::new()),
        }
    }

    /// The value of parameter `name`, with the powers of length and angle it carries.
    ///
    /// # Errors
    ///
    /// When the parameter or one it uses is missing, depends on itself, or does not parse.
    pub fn value(&self, name: &str) -> Result<Quantity, ExpressionError> {
        if let Some(at) = self.position(name) {
            self.settle(at);
        }
        self.known_value(name)
    }

    /// The value a part made in an assembly with these parameters reads for the one called `name`,
    /// as text, see [`Quantity::read_inside`].
    pub(crate) fn read_inside(&self, name: &str) -> Option<String> {
        self.value(name).ok()?.read_inside()
    }

    /// Works out the parameters `tokens` read, up to the first without a value.
    pub(super) fn settle_reads(&self, tokens: &[(Token, Range<usize>)]) {
        for at in self.reads(tokens) {
            self.settle(at);
            if !matches!(self.known.borrow().get(&at), Some(Ok(_))) {
                return;
            }
        }
    }

    /// The value of `name` when its text was read before. A parameter still open depends on itself.
    pub(super) fn known_value(&self, name: &str) -> Outcome {
        let at = self
            .position(name)
            .ok_or_else(|| ExpressionError::UnknownName(name.to_string()))?;
        self.known
            .borrow()
            .get(&at)
            .cloned()
            .unwrap_or_else(|| Err(ExpressionError::Cycle(name.to_string())))
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.index
            .get_or_init(|| {
                let mut index = HashMap::with_capacity(self.parameters.len());
                for (at, parameter) in self.parameters.iter().enumerate() {
                    index.entry(parameter.name.as_str()).or_insert(at);
                }
                index
            })
            .get(name)
            .copied()
    }

    /// The parameters `tokens` read in order of appearance, up to the first name of none.
    fn reads(&self, tokens: &[(Token, Range<usize>)]) -> Vec<usize> {
        names_in(tokens).map_while(|n| self.position(n)).collect()
    }

    fn open(&self, at: usize) -> Open<'a> {
        let parameter = &self.parameters[at];
        let tokens = tokens(&parameter.expression.text);
        let reads = tokens.as_ref().map_or_else(|_| vec![], |t| self.reads(t));
        Open {
            at,
            parameter,
            tokens,
            reads: reads.into_iter(),
        }
    }

    /// Works out parameter `root` and those it reads, keeping the open ones in a list,
    /// since a chain may be longer than the call stack is deep.
    fn settle(&self, root: usize) {
        if self.known.borrow().contains_key(&root) {
            return;
        }
        let mut stack = vec![self.open(root)];
        let mut open = HashSet::from([root]);
        // Parameters that led to one still open, whose own outcome decides theirs.
        let mut circle: Vec<usize> = vec![];
        let mut circle_start = None;
        while let Some(top) = stack.last_mut() {
            let next = top.reads.next().filter(|at| !open.contains(at));
            let state = next.map(|at| (at, self.known.borrow().get(&at).map(Result::is_ok)));
            match state {
                Some((_, Some(true))) => continue,
                Some((at, None)) => {
                    open.insert(at);
                    stack.push(self.open(at));
                    continue;
                }
                Some((_, Some(false))) | None => {}
            }
            let Some(Open {
                at,
                parameter,
                tokens,
                ..
            }) = stack.pop()
            else {
                return;
            };
            open.remove(&at);
            let outcome = tokens
                .and_then(|tokens| parse(tokens, parameter.expression.units, self))
                .map(|(value, _)| value);
            let mut known = self.known.borrow_mut();
            if let Err(ExpressionError::Cycle(name)) = &outcome {
                let start = self.position(name).filter(|start| open.contains(start));
                if let Some(start) = start {
                    circle_start = Some(start);
                    circle.push(at);
                }
            }
            if circle_start == Some(at) {
                circle_start = None;
                for member in std::mem::take(&mut circle) {
                    // Read on its own, a member of the circle is where that starts.
                    let own = match &outcome {
                        Err(ExpressionError::Cycle(_)) => {
                            Err(ExpressionError::Cycle(self.parameters[member].name.clone()))
                        }
                        other => other.clone(),
                    };
                    known.insert(member, own);
                }
            }
            // An error ends the text reading it, so that text needs nothing after it.
            if let Some(reader) = stack.last_mut().filter(|_| outcome.is_err()) {
                reader.reads = vec![].into_iter();
            }
            known.insert(at, outcome);
        }
    }
}
