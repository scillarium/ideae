use super::{GroupCommand, ProjectCommand, TaskCommand as T, sentence};

/// A row says the end of its task in a word, the rest as the palette does, in sentence case.
#[test]
fn a_row_names_its_commands_short() {
    assert_eq!([T::Pause, T::Archive, T::Defer, T::RemoveSide].map(|what| what.in_row(false)), ["Pause", "Archive", "Defer…", "Remove"]);
    assert_eq!(T::Rename.in_row(false), "Rename task…");
    assert_eq!((T::Star.in_row(false), T::Star.in_row(true)), ("Star task".to_string(), "Unstar task".to_string()));
    assert_eq!(sentence(GroupCommand::Stop.name()), "Stop all variants…");
    assert_eq!(sentence(ProjectCommand::ArchiveMerged.name()), "Archive merged tasks…");
}
