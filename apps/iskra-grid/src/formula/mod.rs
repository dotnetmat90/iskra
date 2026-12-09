//! The formula engine: lexer, parser (an Excel-compatible syntax tree), evaluator, the ~90
//! worksheet functions, and the dependency graph that recalculates only what changed. It
//! depends on the model and on nothing of the UI, so the golden tests run headless.

pub mod eval;
pub mod functions;
pub mod graph;
pub mod lexer;
pub mod parser;

pub use parser::{Expr, parse};

#[cfg(test)]
mod golden;
#[cfg(test)]
mod tests;
