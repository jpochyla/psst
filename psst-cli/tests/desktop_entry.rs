// The Debian package installs the GUI binary as `/usr/bin/psst` (see
// .github/workflows/build.yml), so the desktop entry must launch `psst`.
const DESKTOP_ENTRY: &str = include_str!("../../.pkg/psst.desktop");

#[test]
fn desktop_entry_launches_installed_binary() {
    for key in ["TryExec", "Exec"] {
        let prefix = format!("{key}=");
        let value = DESKTOP_ENTRY
            .lines()
            .find_map(|line| line.strip_prefix(prefix.as_str()))
            .unwrap_or_else(|| panic!("missing {key} key"));
        assert!(
            value == "psst" || value.starts_with("psst "),
            "{key} should launch `psst`, got `{value}`"
        );
    }
}
