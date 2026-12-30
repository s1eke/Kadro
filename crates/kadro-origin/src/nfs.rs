//! A folder shared over NFS, as far as a player goes: what is in it can be read.

use std::{io, net::SocketAddr, path::Path};

use nfs3_server::{
    memfs::{MemFs, MemFsConfig},
    tcp::{Builder, NFSTcp},
};
use tokio::task::JoinHandle;

/// Shares the files that are in `folder` now as `/films`. They are kept in
/// memory: small ones only.
pub async fn share(folder: &Path, listen: SocketAddr) -> io::Result<JoinHandle<io::Result<()>>> {
    let mut files = MemFsConfig::default();
    read(folder, "", &mut files)?;
    let films = MemFs::new(files).map_err(|status| io::Error::other(format!("{status:?}")))?;
    let server = Builder::new().read_only_filesystem(films).export_name("films").bind(listen).await?;
    Ok(tokio::spawn(async move { server.handle_forever().await }))
}

fn read(folder: &Path, at: &str, files: &mut MemFsConfig) -> io::Result<()> {
    for entry in folder.read_dir()? {
        let entry = entry?;
        let path = format!("{at}/{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            files.add_dir(&path);
            read(&entry.path(), &path, files)?;
        } else {
            files.add_file(&path, std::fs::read(entry.path())?);
        }
    }
    Ok(())
}
