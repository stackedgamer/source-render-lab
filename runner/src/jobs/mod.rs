// Job files: reading them and running them (docs/runner.md has the contract with the app).

pub mod file;
pub mod run;

pub use run::{run, Options, Outcome};
