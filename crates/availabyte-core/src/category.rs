use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[repr(u8)]
pub enum FileCategory {
    Apps = 0,
    Media = 1,
    Games = 2,
    Dev = 3,
    Documents = 4,
    Archives = 5,
    System = 6,
    #[default]
    Other = 7,
}

impl FileCategory {
    pub const ALL: [FileCategory; 8] = [
        FileCategory::Apps,
        FileCategory::Media,
        FileCategory::Games,
        FileCategory::Dev,
        FileCategory::Documents,
        FileCategory::Archives,
        FileCategory::System,
        FileCategory::Other,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn label(self) -> &'static str {
        match self {
            FileCategory::Apps => "Apps",
            FileCategory::Media => "Media",
            FileCategory::Games => "Games",
            FileCategory::Dev => "Dev & Code",
            FileCategory::Documents => "Documents",
            FileCategory::Archives => "Archives & Images",
            FileCategory::System => "System",
            FileCategory::Other => "Other",
        }
    }

    pub const fn from_index(idx: usize) -> Self {
        match idx {
            0 => FileCategory::Apps,
            1 => FileCategory::Media,
            2 => FileCategory::Games,
            3 => FileCategory::Dev,
            4 => FileCategory::Documents,
            5 => FileCategory::Archives,
            6 => FileCategory::System,
            _ => FileCategory::Other,
        }
    }
}

pub fn classify_file(name: &str, is_dir: bool) -> FileCategory {
    if is_dir {
        let lower = name.to_ascii_lowercase();
        return match lower.as_str() {
            "windows" | "system32" | "syswow64" | "winsxs" | "programdata"
            | "system volume information" | "$recycle.bin" => FileCategory::System,
            "program files" | "program files (x86)" | "applications" => FileCategory::Apps,
            "steamlibrary" | "steam" | "epic games" | "xboxgames" | "riot games" => {
                FileCategory::Games
            }
            "node_modules" | "target" | ".git" | ".venv" | "venv" | "__pycache__" | ".cargo"
            | ".rustup" | "docker" => FileCategory::Dev,
            "videos" | "pictures" | "music" | "movies" | "photos" => FileCategory::Media,
            "documents" | "desktop" => FileCategory::Documents,
            _ => FileCategory::Other,
        };
    }

    let Some((_, ext)) = name.rsplit_once('.') else {
        return FileCategory::Other;
    };

    match ext.to_ascii_lowercase().as_str() {
        // Media (video, audio, image, creative)
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" | "m4v" | "m2ts" | "mts" | "mp3"
        | "flac" | "wav" | "aac" | "ogg" | "m4a" | "opus" | "jpg" | "jpeg" | "png" | "gif"
        | "webp" | "bmp" | "tiff" | "tif" | "svg" | "heic" | "avif" | "raw" | "cr2" | "nef"
        | "psd" | "ai" | "prproj" | "aep" | "blend" => FileCategory::Media,

        // Applications & binaries
        "exe" | "msi" | "msix" | "appx" | "dll" | "app" | "dmg" | "deb" | "rpm" | "appimage"
        | "pkg" | "bat" | "cmd" | "ps1" => FileCategory::Apps,

        // Game assets
        "pak" | "vpk" | "bsa" | "ba2" | "uasset" | "ucas" | "utoc" | "wad" | "rpf" | "forge"
        | "bik" | "bk2" | "sav" => FileCategory::Games,

        // Developer & build artifacts
        "rs" | "toml" | "lock" | "c" | "cc" | "cpp" | "cxx" | "h" | "hpp" | "py" | "pyc"
        | "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "go" | "java" | "class" | "jar"
        | "kt" | "swift" | "cs" | "fs" | "rb" | "php" | "html" | "css" | "scss" | "json"
        | "yaml" | "yml" | "xml" | "sql" | "wasm" | "pdb" | "obj" | "o" | "a" | "lib"
        | "rlib" | "rmeta" | "d" | "ilk" | "exp" | "pch" => FileCategory::Dev,

        // Documents & books
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp"
        | "txt" | "md" | "markdown" | "rtf" | "csv" | "epub" | "mobi" | "tex" => {
            FileCategory::Documents
        }

        // Archives, VM images & installers
        "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst" | "lz4" | "cab" | "iso"
        | "img" | "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" | "ova" | "wim" | "esd" => {
            FileCategory::Archives
        }

        // System files
        "sys" | "evtx" | "etl" | "mui" | "cat" | "inf" | "drv" | "dmp" | "pf" | "regtrans-ms"
        | "blf" | "dat" => FileCategory::System,

        _ => FileCategory::Other,
    }
}
