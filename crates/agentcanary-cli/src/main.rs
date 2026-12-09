//! Entry point of the `agentcanary` binary.

use std::process::ExitCode;

use agentcanary_cli::app::main_with;
use agentcanary_cli::registry::RuleRegistry;

fn main() -> ExitCode {
    main_with(RuleRegistry::builtin())
}
