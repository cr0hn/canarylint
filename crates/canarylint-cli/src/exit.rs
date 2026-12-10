//! Exit code contract.
//!
//! * `0` — the scan finished and no unsuppressed finding meets the failure
//!   threshold (severity at or above the `--severity` value).
//! * `1` — at least one finding meets the threshold.
//! * `2` — a usage, configuration or analysis error prevented a reliable
//!   scan, or every discovered Python file failed to be read or parsed.

/// The three exit codes the CLI can produce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitCode {
    Success,
    Findings,
    Failure,
}

impl ExitCode {
    /// The raw process exit code value.
    #[must_use]
    pub const fn value(self) -> i32 {
        match self {
            Self::Success => 0,
            Self::Findings => 1,
            Self::Failure => 2,
        }
    }
}
