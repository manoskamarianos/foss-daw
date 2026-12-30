//! Opening a `.vst3` bundle: finding the binary inside it, loading it, and getting its factory.

use std::error::Error;
#[cfg(target_os = "linux")]
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use vst3::ComPtr;
use vst3::Steinberg::IPluginFactory;

/// A loaded VST3 binary and its plugin factory.
///
/// Every plugin object made from it keeps it alive (through an `Arc`), because unloading
/// the binary while its objects exist would leave them pointing at freed code.
pub(crate) struct Module {
    /// `Option` so `drop` can release it before the module's exit function runs.
    factory: Option<ComPtr<IPluginFactory>>,
    /// The module's exit function, called once everything from it is gone.
    exit: Option<unsafe extern "C" fn() -> bool>,
    /// Must outlive everything above: it holds the code they point into.
    _library: libloading::Library,
}

impl Module {
    /// Loads the binary inside a `.vst3` bundle.
    pub(crate) fn open(bundle: &str) -> Result<Self, Box<dyn Error>> {
        let binary = binary_path(Path::new(bundle))?;
        if !binary.exists() {
            return Err(format!("{bundle}: no binary for this OS at {}", binary.display()).into());
        }

        // SAFETY: loading a plugin runs its code. We only load files the user chose.
        let (library, exit) = unsafe { load_library(&binary)? };

        type GetFactory = unsafe extern "system" fn() -> *mut IPluginFactory;
        // SAFETY: `GetPluginFactory` has this signature in every VST3 binary.
        let factory = unsafe {
            let get_factory = library.get::<GetFactory>(b"GetPluginFactory\0")?;
            ComPtr::from_raw(get_factory())
        }
        .ok_or("the plugin has no factory")?;

        Ok(Self {
            factory: Some(factory),
            exit,
            _library: library,
        })
    }

    pub(crate) fn factory(&self) -> &ComPtr<IPluginFactory> {
        self.factory
            .as_ref()
            .expect("the factory exists until drop")
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // Release the factory, then tell the module we're done, then (after this)
        // unload the binary.
        self.factory = None;
        if let Some(exit) = self.exit {
            // SAFETY: the module's own exit function, called once after its entry function.
            unsafe { exit() };
        }
    }
}

/// Where the binary is inside a bundle: `Name.vst3/Contents/<arch>-<os>/Name.<ext>`.
fn binary_path(bundle: &Path) -> Result<PathBuf, Box<dyn Error>> {
    // Some old Windows plugins are a single file instead of a folder.
    if bundle.is_file() {
        return Ok(bundle.to_path_buf());
    }
    let name = bundle
        .file_stem()
        .and_then(|n| n.to_str())
        .ok_or("the bundle has no name")?;
    let arch = std::env::consts::ARCH;

    #[cfg(target_os = "linux")]
    return Ok(bundle.join(format!("Contents/{arch}-linux/{name}.so")));
    #[cfg(target_os = "windows")]
    return Ok(bundle.join(format!("Contents/{arch}-win/{name}.vst3")));
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = (name, arch);
        Err("loading VST3 plugins isn't supported on this OS yet".into())
    }
}

/// Loads the binary and calls its entry function, which each OS names differently.
/// Returns the library and the matching exit function, if the module has one.
#[cfg(target_os = "linux")]
unsafe fn load_library(
    binary: &Path,
) -> Result<(libloading::Library, Option<unsafe extern "C" fn() -> bool>), Box<dyn Error>> {
    use libloading::os::unix::{Library, RTLD_LAZY, RTLD_LOCAL};

    // On Linux the entry function wants the library's own handle, so open it the Unix way.
    let library = unsafe { Library::open(Some(binary), RTLD_LAZY | RTLD_LOCAL)? };
    let raw = library.into_raw();
    // SAFETY: `raw` came from `into_raw` just above.
    let library = unsafe { Library::from_raw(raw) };

    type Entry = unsafe extern "C" fn(*mut c_void) -> bool;
    if let Ok(entry) = unsafe { library.get::<Entry>(b"ModuleEntry\0") }
        && !unsafe { entry(raw) }
    {
        return Err("the plugin failed to start (ModuleEntry)".into());
    }
    let exit = unsafe { library.get::<unsafe extern "C" fn() -> bool>(b"ModuleExit\0") }
        .ok()
        .map(|exit| *exit);
    Ok((library.into(), exit))
}

#[cfg(not(target_os = "linux"))]
unsafe fn load_library(
    binary: &Path,
) -> Result<(libloading::Library, Option<unsafe extern "C" fn() -> bool>), Box<dyn Error>> {
    let library = unsafe { libloading::Library::new(binary)? };
    type Entry = unsafe extern "C" fn() -> bool;
    if let Ok(entry) = unsafe { library.get::<Entry>(b"InitDll\0") }
        && !unsafe { entry() }
    {
        return Err("the plugin failed to start (InitDll)".into());
    }
    let exit = unsafe { library.get::<unsafe extern "C" fn() -> bool>(b"ExitDll\0") }
        .ok()
        .map(|exit| *exit);
    Ok((library, exit))
}
