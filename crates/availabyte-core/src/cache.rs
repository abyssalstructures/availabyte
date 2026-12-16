use serde::{Deserialize, Serialize};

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
    LocalModels,
}

impl CacheType {
    pub const ALL: [Self; 10] = [
        Self::NodeModules,
        Self::WebBuilds,
        Self::PythonEnvironments,
        Self::PythonBytecode,
        Self::PackageDownloads,
        Self::BuildOutputs,
        Self::Gradle,
        Self::NuGet,
        Self::Shaders,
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
            Self::LocalModels => {
                "Back up custom models before removing them. Other models may require a large download."
            }
        }
    }

    /// Match only specific subdirectories of shared homes such as .cache,
    /// .gradle and .nuget. The parent can contain credentials and preferences.
    pub(crate) fn for_directory(parent: &str, name: &str) -> Option<Self> {
        let under = |dir: &str| parent.eq_ignore_ascii_case(dir);
        match name.to_ascii_lowercase().as_str() {
            "node_modules" => Some(Self::NodeModules),
            ".next" | ".parcel-cache" | ".turbo" => Some(Self::WebBuilds),
            ".venv" => Some(Self::PythonEnvironments),
            "__pycache__" => Some(Self::PythonBytecode),
            "shadercache" | "dx_cache" | "dxcache" | "glcache" | "d3dscache" => Some(Self::Shaders),
            "caches" if under(".gradle") => Some(Self::Gradle),
            "packages" if under(".nuget") => Some(Self::NuGet),
            "pip" | "uv" | "yarn" | "pnpm" if under(".cache") => Some(Self::PackageDownloads),
            "models" if under(".ollama") || under(".lmstudio") || under("lm-studio") => {
                Some(Self::LocalModels)
            }
            "llama.cpp" if under(".cache") => Some(Self::LocalModels),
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

    pub(crate) fn source<'a>(self, parent: &str, name: &'a str) -> &'a str {
        match self {
            Self::LocalModels if parent.eq_ignore_ascii_case("hub") => "Hugging Face",
            Self::LocalModels if parent.eq_ignore_ascii_case(".ollama") => "Ollama",
            Self::LocalModels if name.eq_ignore_ascii_case("models") => "LM Studio",
            Self::Gradle => ".gradle/caches",
            Self::NuGet => ".nuget/packages",
            _ => name,
        }
    }
}
