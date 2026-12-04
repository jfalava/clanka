//! `clanka list`, `export` and `import`: seeing which companions are set up
//! here, and moving one to another machine as a directory of three files.

use crate::actions;
use anyhow::Result;
use clanka::setup::{self, Paths, SharedEmbedder};
use clanka_protocol::model::Check;
use std::path::Path;

/// Every companion under the souls directory. Opens no database, so it needs
/// neither keys nor the embedding model.
pub fn list(paths: &Paths) -> Result<()> {
    let souls = crate::actions::list(paths)?;
    if souls.is_empty() {
        clanka::ui::print(&format!(
            "No companions in {}. Make one with `clanka init <name>`.",
            paths.souls.display()
        ));
        return Ok(());
    }
    for listed in souls {
        let (Some(name), Some(id)) = (&listed.name, listed.id) else {
            let why = listed.error.as_deref().unwrap_or_default();
            clanka::ui::print(&format!("?  {}\n   does not load: {why}", listed.soul));
            continue;
        };
        let memory = match listed.db_bytes {
            Some(bytes) => format!("{:.1} MB of memory", bytes as f64 / 1_048_576.0),
            None => "never opened".into(),
        };
        clanka::ui::print(&format!("{name}  {}\n   {id}, {memory}", listed.soul));
    }
    Ok(())
}

/// `clanka export`, printed.
pub fn export(paths: &Paths, soul_path: &Path, dir: &Path) -> Result<()> {
    let exported = actions::export(paths, soul_path, dir)?;
    clanka::ui::success(&format!(
        "Exported {} ({}) to {}.\nIt holds the database key in plain text beside the \
         database: anyone who gets the directory can read every memory. Move it over a channel \
         you trust, `clanka import` it there, then delete it.",
        exported.name, exported.id, exported.dir
    ));
    if !exported.lore.is_empty() {
        clanka::ui::print(&format!(
            "Its lore ({}) is not in the export: copy {} too, or clone it if it is a git \
             repository.",
            exported.lore.join(", "),
            exported.lore_dir
        ));
    }
    Ok(())
}

/// `clanka import`, printed. Opening it to check it needs the embedding
/// model; without it the import itself is still fine.
pub fn import(paths: &Paths, dir: &Path) -> Result<()> {
    let open = |soul: &Path| setup::open(paths, soul, SharedEmbedder::load(paths)?, None);
    let imported = actions::import(paths, dir, open, &mut |_| {})?;
    let note = match &imported.check {
        Check::Opened => String::new(),
        Check::Unchecked { why } => format!("\nNot opened to check it: {why}."),
        Check::Reembed { stored } => format!(
            "\nIts vectors come from another embedding model ({stored}): run `clanka doctor \
             reembed {}` before talking with it.",
            imported.soul
        ),
    };
    clanka::ui::success(&format!(
        "Imported {} ({}): {}{note}\nDelete {} once it works: it holds the key in plain text.",
        imported.name,
        imported.id,
        imported.soul,
        dir.display()
    ));
    for missing in &imported.missing_lore {
        clanka::ui::print(&format!(
            "Its {missing}: copy the lore from the other machine into {}.",
            imported.lore_dir
        ));
    }
    Ok(())
}
