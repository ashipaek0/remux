//! Safety classification and access modes.
//!
//! A Remux API key is always a full-admin credential, so the server cannot
//! limit what an MCP client may do. All restrictions live here.

use strum::{Display, EnumString};

/// How dangerous a tool is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Display)]
pub enum Safety {
    /// Never changes state.
    Read,
    /// Changes state in a way that is easy to undo or redo.
    Write,
    /// Deletes data, changes access, or interrupts the server.
    Destructive,
}

/// What the operator permits this MCP process to do.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Display, EnumString, Default,
)]
#[strum(serialize_all = "lowercase", ascii_case_insensitive)]
pub enum Mode {
    /// Read-only tools.
    #[default]
    ReadOnly,
    /// Reads plus reversible writes.
    Standard,
    /// Everything, destructive tools included (each still needs `confirm`).
    Full,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Denied {
    #[error(
        "tool `{tool}` is {safety} and needs REMUX_MCP_MODE={needed}; current mode is {mode}"
    )]
    Mode {
        tool: String,
        safety: Safety,
        needed: Mode,
        mode: Mode,
    },
    #[error(
        "tool `{tool}` is destructive: call it again with `confirm: true` to proceed"
    )]
    NeedsConfirm { tool: String },
}

/// The mode a tool of the given class needs.
pub fn required_mode(safety: Safety, secret: bool) -> Mode {
    match (safety, secret) {
        (_, true) | (Safety::Destructive, _) => Mode::Full,
        (Safety::Write, _) => Mode::Standard,
        (Safety::Read, _) => Mode::ReadOnly,
    }
}

/// Decide whether a call may proceed.
pub fn check(
    tool: &str,
    safety: Safety,
    secret: bool,
    mode: Mode,
    confirmed: bool,
) -> Result<(), Denied> {
    let needed = required_mode(safety, secret);
    if mode < needed {
        return Err(Denied::Mode {
            tool: tool.into(),
            safety,
            needed,
            mode,
        });
    }
    if safety == Safety::Destructive && !confirmed {
        return Err(Denied::NeedsConfirm { tool: tool.into() });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readonly_allows_only_reads() {
        assert!(check("t", Safety::Read, false, Mode::ReadOnly, false).is_ok());
        assert!(matches!(
            check("t", Safety::Write, false, Mode::ReadOnly, false),
            Err(Denied::Mode { .. })
        ));
    }

    #[test]
    fn standard_allows_writes_not_destructive() {
        assert!(check("t", Safety::Write, false, Mode::Standard, false).is_ok());
        assert!(matches!(
            check("t", Safety::Destructive, false, Mode::Standard, true),
            Err(Denied::Mode { .. })
        ));
    }

    #[test]
    fn destructive_needs_full_and_confirm() {
        assert_eq!(
            check("t", Safety::Destructive, false, Mode::Full, false),
            Err(Denied::NeedsConfirm { tool: "t".into() })
        );
        assert!(check("t", Safety::Destructive, false, Mode::Full, true).is_ok());
    }

    #[test]
    fn secret_reads_need_full() {
        assert!(check("t", Safety::Read, true, Mode::Standard, false).is_err());
        assert!(check("t", Safety::Read, true, Mode::Full, false).is_ok());
    }

    #[test]
    fn mode_parses_case_insensitively() {
        assert_eq!(
            "ReadOnly"
                .parse::<Mode>()
                .unwrap(),
            Mode::ReadOnly
        );
        assert_eq!(
            "FULL"
                .parse::<Mode>()
                .unwrap(),
            Mode::Full
        );
        assert!(
            "bogus"
                .parse::<Mode>()
                .is_err()
        );
    }
}
