//! Stable error codes, exit codes, and the one-line fix an agent should relay.
//!
//! Exit codes are part of the interface (see `canvas guide errors`). A partial or stale answer is
//! not an error: it exits 0 and says so in its first line, because hosts treat non-zero as failure.
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Usage,
    AuthRequired,
    AuthInvalid,
    NotFound,
    Ambiguous,
    Unavailable,
    RateLimited,
    PermissionDenied,
    NetworkBlocked,
    WritesDisabled,
    PlanInvalid,
    StateUncertain,
    Internal,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::AuthRequired => "auth_required",
            Self::AuthInvalid => "auth_invalid",
            Self::NotFound => "not_found",
            Self::Ambiguous => "ambiguous",
            Self::Unavailable => "unavailable",
            Self::RateLimited => "rate_limited",
            Self::PermissionDenied => "permission_denied",
            Self::NetworkBlocked => "network_blocked",
            Self::WritesDisabled => "writes_disabled",
            Self::PlanInvalid => "plan_invalid",
            Self::StateUncertain => "state_uncertain",
            Self::Internal => "internal",
        }
    }

    pub fn exit(self) -> i32 {
        match self {
            Self::Internal => 1,
            Self::Usage => 2,
            Self::AuthRequired | Self::AuthInvalid => 3,
            Self::NotFound | Self::Ambiguous => 4,
            Self::Unavailable => 5,
            Self::RateLimited => 6,
            Self::PermissionDenied | Self::NetworkBlocked | Self::WritesDisabled => 7,
            Self::PlanInvalid => 8,
            Self::StateUncertain => 9,
        }
    }

    /// Only reads may be retried, and only for transient causes. Commit failures never are.
    pub fn retryable(self) -> bool {
        matches!(self, Self::Unavailable | Self::RateLimited)
    }
}

#[derive(Debug)]
pub struct Error {
    pub code: Code,
    pub message: String,
    pub fix: Option<String>,
    pub candidates: Vec<String>,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), fix: None, candidates: Vec::new() }
    }
    pub fn fix(mut self, fix: impl Into<String>) -> Self {
        self.fix = Some(fix.into());
        self
    }
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(Code::Usage, message).fix("Run `canvas guide` or `canvas <command> --help`.")
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(Code::NotFound, message)
    }
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(Code::Internal, message)
    }
    pub fn auth_required(message: impl Into<String>) -> Self {
        Self::new(Code::AuthRequired, message).fix("Ask the user to run `canvas auth setup` in their own terminal. Never paste a token into chat.")
    }
    pub fn uncertain(message: impl Into<String>) -> Self {
        Self::new(Code::StateUncertain, message).fix("Do NOT retry. Read the target with `canvas show <ref>` and tell the user what happened.")
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::internal(format!("file error: {error}"))
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::internal(format!("data error: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_are_stable_and_commit_failures_never_retry() {
        assert_eq!(Code::AuthRequired.exit(), 3);
        assert_eq!(Code::StateUncertain.exit(), 9);
        assert!(!Code::StateUncertain.retryable());
        assert!(!Code::PlanInvalid.retryable());
        assert!(Code::RateLimited.retryable());
    }
}
