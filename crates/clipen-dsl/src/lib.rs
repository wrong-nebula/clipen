//! `Clipen-Pipe` declarative 2D vector DSL lexer, parser, evaluator, spec, and GBNF.

pub mod eval;
pub mod parser;
pub mod spec;

pub use eval::{eval_script, EvalError, EvalOptions};
pub use spec::{GBNF_GRAMMAR, SPEC_TEXT};
