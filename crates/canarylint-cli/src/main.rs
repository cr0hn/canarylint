//! Entry point of the `canarylint` binary.

use std::process::ExitCode;

use canarylint_cli::app::main_with;
use canarylint_cli::registry::RuleRegistry;

fn main() -> ExitCode {
    main_with(RuleRegistry::builtin())
}
