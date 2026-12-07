//! Dev only (`--features demo`): FAX as a standalone app, for screenshots.
fn main() {
    nih_plug::nih_export_standalone::<fax::Fax>();
}
