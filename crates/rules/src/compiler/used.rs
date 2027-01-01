//! Which rules write an expression, in the order of their instructions.
use std::rc::Rc;

/// The rules whose instructions the compiler inserts, in this order, and `None` for a branch
/// around a copy. The number of a rule is its place in [`super::Compiler::rules`].
///
/// Equal parts share their memory. A few rewrites can make billions of instructions, all with
/// the same rules, so nothing may list them unless it knows that they are few.
#[derive(Clone, Debug, Default)]
pub struct Used(Option<Rc<Part>>);

#[derive(Debug)]
enum Part {
    One(Option<usize>),
    /// The first one's instructions come first.
    Both(Used, Used),
}

impl Used {
    pub(super) fn push(&mut self, rule: Option<usize>) {
        self.extend(&Self(Some(Rc::new(Part::One(rule)))));
    }

    pub(super) fn extend(&mut self, next: &Self) {
        if self.0.is_none() {
            self.clone_from(next);
        } else if next.0.is_some() {
            let before = std::mem::take(self);
            self.0 = Some(Rc::new(Part::Both(before, next.clone())));
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Option<usize>> {
        let mut open = vec![self];
        std::iter::from_fn(move || {
            loop {
                match open.pop()?.0.as_deref() {
                    None => {}
                    Some(Part::One(rule)) => return Some(*rule),
                    Some(Part::Both(first, second)) => open.extend([second, first]),
                }
            }
        })
    }
}
