#![allow(dead_code)]

use std::path::Path;

pub fn write_skill(
    root: &Path,
    dir_name: &str,
    name: &str,
    description: &str,
    triggers: &[&str],
    body: &str,
) {
    let dir = root.join(dir_name);
    std::fs::create_dir_all(&dir).unwrap();
    let mut content = String::new();
    content.push_str("---\n");
    content.push_str(&format!("name: {name}\n"));
    content.push_str(&format!(
        "description: \"{}\"\n",
        description.replace('"', "'")
    ));
    if !triggers.is_empty() {
        content.push_str("triggers:\n");
        for trigger in triggers {
            content.push_str(&format!("  - \"{trigger}\"\n"));
        }
    }
    content.push_str("---\n\n");
    content.push_str(body);
    content.push('\n');
    std::fs::write(dir.join("SKILL.md"), content).unwrap();
}
