use crate::common::Workspace;
use crate::sqlite_fixture::{IndexFixture, MetadataVersion};
use std::{fs, ops::Deref, path::PathBuf};

#[derive(Clone, Copy, Debug)]
pub enum RebuildCause {
    Schema,
    Adapter,
    ExplicitManifest,
    ManifestDigest,
}

impl RebuildCause {
    pub const ALL: [Self; 4] = [
        Self::Schema,
        Self::Adapter,
        Self::ExplicitManifest,
        Self::ManifestDigest,
    ];

    pub fn changed_path(self) -> &'static str {
        match self {
            Self::ExplicitManifest => "requirements.txt",
            _ => "src/main.rs",
        }
    }
}

pub struct CacheFixture(Workspace);

impl Deref for CacheFixture {
    type Target = Workspace;

    fn deref(&self) -> &Workspace {
        &self.0
    }
}

impl CacheFixture {
    pub fn new() -> Self {
        let workspace = Workspace::new();
        workspace.write("acdd.yaml", "roots: [src]\n");
        workspace.write("requirements.txt", "requests>=2.0\n");
        workspace.write(
            "src/main.rs",
            &format!(
                "pub fn isolated() {{ let identity = {:?}; }}\n",
                workspace.root()
            ),
        );
        Self(workspace)
    }

    pub fn directory(&self) -> PathBuf {
        self.path(".acdd/extraction-cache")
    }

    pub fn prepare_fallback(&self, cause: RebuildCause) {
        self.build();
        match cause {
            RebuildCause::Schema => {
                let index = IndexFixture::open(&self.db());
                index.outdated(MetadataVersion::Schema);
            }
            RebuildCause::Adapter => {
                self.write("acdd.yaml", "roots: [src]\nadapter_version: changed\n");
            }
            RebuildCause::ExplicitManifest | RebuildCause::ManifestDigest => {
                self.write("requirements.txt", "requests>=2.1\n");
            }
        }
    }

    pub fn copy_source_from(&self, other: &Self) {
        self.write(
            "src/main.rs",
            &fs::read_to_string(other.path("src/main.rs")).unwrap(),
        );
    }

    pub fn isolated_symbol_count(&self) -> rusqlite::Result<i64> {
        self.open().query_row(
            "SELECT count(*) FROM nodes WHERE name='isolated'",
            [],
            |row| row.get(0),
        )
    }
}
