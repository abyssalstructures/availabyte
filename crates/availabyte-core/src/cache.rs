use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::tree::{DiskTree, NodeId};

/// Stable settings keys are independent of the labels shown in Smart Insights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheType {
    NodeModules,
    WebBuilds,
    PythonEnvironments,
    PythonBytecode,
    PackageDownloads,
    BuildOutputs,
    Gradle,
    NuGet,
    Shaders,
    Xcode,
    CocoaPods,
    Carthage,
    LocalModels,
}

impl CacheType {
    pub const ALL: [Self; 13] = [
        Self::NodeModules,
        Self::WebBuilds,
        Self::PythonEnvironments,
        Self::PythonBytecode,
        Self::PackageDownloads,
        Self::BuildOutputs,
        Self::Gradle,
        Self::NuGet,
        Self::Shaders,
        Self::Xcode,
        Self::CocoaPods,
        Self::Carthage,
        Self::LocalModels,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::NodeModules => "Node.js dependencies",
            Self::WebBuilds => "Web build caches",
            Self::PythonEnvironments => "Python environments",
            Self::PythonBytecode => "Python bytecode",
            Self::PackageDownloads => "Package downloads",
            Self::BuildOutputs => "Build outputs",
            Self::Gradle => "Gradle caches",
            Self::NuGet => "NuGet packages",
            Self::Shaders => "Shader caches",
            Self::Xcode => "Xcode DerivedData",
            Self::CocoaPods => "CocoaPods dependencies",
            Self::Carthage => "Carthage builds and downloads",
            Self::LocalModels => "Local LLM caches",
        }
    }

    pub const fn guidance(self) -> &'static str {
        match self {
            Self::NodeModules => {
                "Reinstall project dependencies before running these projects again."
            }
            Self::WebBuilds | Self::BuildOutputs => {
                "Check for custom outputs before removing these folders. The next build may take longer."
            }
            Self::PythonEnvironments => {
                "Check that you can recreate these environments and reinstall their packages."
            }
            Self::PythonBytecode => "Python can regenerate bytecode when it loads these modules.",
            Self::PackageDownloads | Self::Gradle | Self::NuGet => {
                "Your package manager may need to download these files again."
            }
            Self::Shaders => "Games and apps may stutter while shaders are recompiled.",
            Self::Xcode => "Xcode will rebuild indexes and intermediate build products.",
            Self::CocoaPods => {
                "Check for local changes before reinstalling dependencies with pod install."
            }
            Self::Carthage => "Carthage may need to download and rebuild these frameworks.",
            Self::LocalModels => {
                "Back up custom models before removing them. Other models may require a large download."
            }
        }
    }

    /// Some stores contain complete packages. Removing a package's internal
    /// files individually would corrupt the store. Models are always separate.
    pub fn owns(self, nested: Self) -> bool {
        self == nested
            || self == Self::LocalModels
            || (nested != Self::LocalModels
                && matches!(
                    self,
                    Self::PackageDownloads
                        | Self::Gradle
                        | Self::NuGet
                        | Self::CocoaPods
                        | Self::Carthage
                        | Self::Xcode
                ))
            || (matches!(
                self,
                Self::PythonEnvironments | Self::BuildOutputs | Self::NodeModules | Self::WebBuilds
            ) && matches!(
                nested,
                Self::NodeModules | Self::PythonBytecode | Self::WebBuilds
            ))
    }

    /// A custom scan can start inside a store, above which there are no nodes
    /// in the scan tree. Apply the same ownership rules to the path itself.
    pub fn containing(path: &Path) -> Option<Self> {
        fn dir_name(path: &Path) -> Option<&str> {
            path.file_name()?.to_str()
        }

        let mut store = None;
        for dir in path.ancestors() {
            let Some(name) = dir_name(dir) else {
                continue;
            };
            let parent = dir.parent();
            if let Some(outer) = Self::for_directory(
                parent
                    .and_then(Path::parent)
                    .and_then(dir_name)
                    .unwrap_or(""),
                parent.and_then(dir_name).unwrap_or(""),
                name,
            ) && store.is_none_or(|inner| outer.owns(inner))
            {
                store = Some(outer);
            }
        }
        store
    }

    /// Match only specific subdirectories of shared homes such as .cache,
    /// .gradle and .nuget. The parent can contain credentials and preferences.
    pub(crate) fn for_directory(grandparent: &str, parent: &str, name: &str) -> Option<Self> {
        let under = |dir: &str| parent.eq_ignore_ascii_case(dir);
        let mac_caches = under("Caches") && grandparent.eq_ignore_ascii_case("Library");
        let windows_local = under("Local") && grandparent.eq_ignore_ascii_case("AppData");
        match name.to_ascii_lowercase().as_str() {
            "node_modules" => Some(Self::NodeModules),
            ".next" | ".parcel-cache" | ".turbo" => Some(Self::WebBuilds),
            ".venv" => Some(Self::PythonEnvironments),
            "__pycache__" => Some(Self::PythonBytecode),
            "shadercache" | "dx_cache" | "dxcache" | "glcache" | "d3dscache" => Some(Self::Shaders),
            "caches" if under(".gradle") => Some(Self::Gradle),
            "packages" if under(".nuget") => Some(Self::NuGet),
            "deriveddata" if under("Xcode") => Some(Self::Xcode),
            "cocoapods" if mac_caches => Some(Self::CocoaPods),
            "build" if under("Carthage") => Some(Self::Carthage),
            "org.carthage.carthagekit" if mac_caches => Some(Self::Carthage),
            "pip" | "uv" | "yarn" | "pnpm" if under(".cache") || mac_caches => {
                Some(Self::PackageDownloads)
            }
            "cache"
                if grandparent.eq_ignore_ascii_case("Local")
                    && (under("pip") || under("uv") || under("yarn") || under("pnpm")) =>
            {
                Some(Self::PackageDownloads)
            }
            "pnpm-cache" if windows_local => Some(Self::PackageDownloads),
            "models" if under(".ollama") || under(".lmstudio") || under("lm-studio") => {
                Some(Self::LocalModels)
            }
            "llama.cpp" if under(".cache") || mac_caches || windows_local => {
                Some(Self::LocalModels)
            }
            // The Hugging Face Hub also stores datasets and spaces.
            repo if repo.starts_with("models--")
                && repo.len() > "models--".len()
                && under("hub") =>
            {
                Some(Self::LocalModels)
            }
            _ => None,
        }
    }

    pub(crate) fn source<'a>(self, parent: &'a str, name: &'a str) -> &'a str {
        match self {
            Self::LocalModels if parent.eq_ignore_ascii_case("hub") => "Hugging Face",
            Self::LocalModels if parent.eq_ignore_ascii_case(".ollama") => "Ollama",
            Self::LocalModels if name.eq_ignore_ascii_case("models") => "LM Studio",
            Self::Gradle => ".gradle/caches",
            Self::NuGet => ".nuget/packages",
            Self::Carthage if parent.eq_ignore_ascii_case("Carthage") => "Carthage/Build",
            Self::PackageDownloads if name.eq_ignore_ascii_case("cache") => parent,
            _ => name,
        }
    }
}

fn has_child_named(tree: &DiskTree, dir_id: NodeId, target_name: &str) -> bool {
    let mut cur = tree.node(dir_id).first_child;
    while !cur.is_none() {
        let child = tree.node(cur);
        if !child.is_removed() && tree.name(cur).eq_ignore_ascii_case(target_name) {
            return true;
        }
        cur = child.next_sibling;
    }
    false
}

pub(crate) fn cache_type_from_markers(tree: &DiskTree, id: NodeId) -> Option<CacheType> {
    let name = tree.name(id);
    let parent = tree.node(id).parent;

    if name.eq_ignore_ascii_case("Pods") && has_child_named(tree, id, "Manifest.lock") {
        return Some(CacheType::CocoaPods);
    }

    if name.eq_ignore_ascii_case("target") {
        let sibling_marker = !parent.is_none()
            && (has_child_named(tree, parent, "Cargo.toml")
                || has_child_named(tree, parent, "pom.xml"));
        return (sibling_marker
            || has_child_named(tree, id, ".rustc_info.json")
            || has_child_named(tree, id, "CACHEDIR.TAG"))
        .then_some(CacheType::BuildOutputs);
    }

    if name.eq_ignore_ascii_case("build_cache") {
        if has_child_named(tree, id, "CACHEDIR.TAG") {
            return Some(CacheType::BuildOutputs);
        }
        if !parent.is_none() {
            let parent_name = tree.name(parent);
            return (parent_name.eq_ignore_ascii_case("appdata")
                || parent_name.eq_ignore_ascii_case("local")
                || parent_name.eq_ignore_ascii_case("caches")
                || has_child_named(tree, parent, ".config")
                || has_child_named(tree, parent, ".local"))
            .then_some(CacheType::BuildOutputs);
        }
    }

    None
}
