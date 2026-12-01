//! Exercise the production scanned ZIP/7z/RAR importer against an isolated library.
fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let home = args
        .next()
        .ok_or("Usage: import_zip LIBRARY_HOME ARCHIVE.zip|ARCHIVE.7z|ARCHIVE.rar...")?;
    let paths: Vec<std::path::PathBuf> = args.map(Into::into).collect();
    let mut store = frontend_core::Store::open(std::path::Path::new(&home))?;
    let prepared = frontend_core::prepare_zip_import(
        &paths,
        &store.home,
        &store.settings.profiles,
        |stage| println!("{stage}"),
    )?;
    let (count, warnings) = prepared.commit(&mut store)?;
    println!("Added {count} games. {}", warnings.join("\n"));
    for game in &store.library.games {
        println!("{}: {} -> {}", game.system, game.title, game.path.display());
    }
    Ok(())
}
