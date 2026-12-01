use std::path::PathBuf;

pub(crate) fn socket_path() -> Option<PathBuf> {
    std::env::var_os("ISLAND_SOCKET").map(PathBuf::from).or_else(default_socket_path)
}

#[cfg(unix)]
fn default_socket_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join("Library/Application Support/AgentIsland/island.sock"))
}

#[cfg(windows)]
fn default_socket_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(p).join("AgentIsland").join("island.sock"))
}
