//! The Win32 shell. This change brings its building blocks: drawing helpers and settings in the registry.
// Window handles are raw pointers that Win32 validates itself; these wrappers never dereference them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]
pub mod settings;
pub mod util;
