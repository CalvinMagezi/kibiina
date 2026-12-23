//! A path inside a release or a kept folder: relative, plain, and safe to make
//! on any disk.

/// Most bytes in a whole path.
pub const MAX_PATH_BYTES: usize = 240;
const MAX_PART_BYTES: usize = 120;

/// Check a path from an entry, a release or the disk.
pub fn check_path(p: &str) -> Result<(), &'static str> {
    if p.is_empty() || p.len() > MAX_PATH_BYTES {
        return Err("the path is empty or too long");
    }
    for part in p.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err("the path has an empty part or goes up a folder");
        }
        if part.starts_with('.') {
            return Err("hidden names are not kept");
        }
        if part.len() > MAX_PART_BYTES {
            return Err("a name in the path is too long");
        }
        if part
            .chars()
            .any(|c| c.is_control() || c == '\\' || c == ':')
        {
            return Err("the name has a character that is not allowed");
        }
        if part.ends_with(' ') || part.ends_with('.') {
            return Err("a name ends with a space or a dot");
        }
    }
    Ok(())
}
