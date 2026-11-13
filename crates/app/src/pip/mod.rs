//! The Pip window (built in a later task); for now only the pages the popover can ask for.

/// A page of the Pip window the popover can open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // `Cvs` is requested by the Pip window itself (next task)
pub enum PipPage {
    Profile,
    Cvs,
    Connection,
}
