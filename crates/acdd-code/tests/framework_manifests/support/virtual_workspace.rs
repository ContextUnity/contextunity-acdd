use super::*;

#[derive(Default)]
pub(crate) struct VirtualWorkspace {
    pub(in super::super) files: BTreeMap<String, String>,
}

pub(in super::super) struct FrameworkIndex {
    pub(in super::super) registry: std::sync::Arc<DependencyRegistry>,
    pub(in super::super) conn: Connection,
}

impl VirtualWorkspace {
    pub(in super::super) fn from_files(files: &[(&str, &str)]) -> Self {
        Self::from_map(
            files
                .iter()
                .map(|&(path, source)| (path.to_owned(), source.to_owned()))
                .collect(),
        )
    }

    pub(in super::super) fn from_map(files: BTreeMap<String, String>) -> Self {
        Self { files }
    }

    pub(in super::super) fn write(&mut self, path: impl Into<String>, source: &str) {
        self.files.insert(path.into(), source.to_owned());
    }

    pub(in super::super) fn index(&self) -> anyhow::Result<FrameworkIndex> {
        let mut manifests: Vec<_> = self
            .files
            .iter()
            .filter(|(path, _)| {
                path.starts_with(".acdd/frameworks/")
                    || languages::dependency_registry::is_dependency_manifest_filename(
                        path.rsplit('/').next().unwrap(),
                    )
            })
            .map(|(path, source)| (path.as_str(), source.as_str()))
            .collect();
        manifests.sort_by_key(|(path, _)| path.starts_with(".acdd/frameworks/"));
        let harness = FrameworkHarness::from_manifests(&manifests)?;
        let conn = self.index_with_registry(&harness.registry)?;
        Ok(FrameworkIndex {
            registry: harness.registry,
            conn,
        })
    }

    pub(in super::super) fn index_with_registry(
        &self,
        registry: &DependencyRegistry,
    ) -> anyhow::Result<Connection> {
        use acdd_core::config::Adapter;
        let root = std::path::Path::new("/__acdd_virtual_workspace__");
        let adapter = Adapter {
            roots: vec![root.into()],
            ..Default::default()
        };
        self.index_with_registry_and_adapter(registry, &adapter)
    }

    pub(in super::super) fn index_with_registry_and_adapter(
        &self,
        registry: &DependencyRegistry,
        adapter: &acdd_core::config::Adapter,
    ) -> anyhow::Result<Connection> {
        use acdd_code::models::FileEntry;
        let mut entries = Vec::new();
        let mut facts = BTreeMap::new();
        for (path, source) in &self.files {
            if path.starts_with(".acdd/") || path == "acdd.yaml" {
                continue;
            }
            let Some(profile) = languages::for_path(std::path::Path::new(path)) else {
                continue;
            };
            entries.push(FileEntry {
                path: path.clone(),
                digest: commitments::hash(source.as_bytes()),
                bytes: source.len() as u64,
                mtime_ns: 0,
                identity: [0; 3],
                language: profile.id().to_owned(),
                is_doc: false,
                role: Default::default(),
            });
            facts.insert(
                path.clone(),
                ast::extract_typed_with_registry(
                    path,
                    profile.id(),
                    source,
                    acdd_core::file_roles::classify_path(path),
                    registry,
                )?,
            );
        }
        ast::route_includes::compose_route_includes(&mut facts);
        acdd_code::pipeline::component_graph::components(&mut facts);
        let graph = linker::link_compact_with_typed_registry(&facts, None, None, registry);
        let mut conn = Connection::open_in_memory()?;
        let root = std::path::Path::new("/__acdd_virtual_workspace__");
        writer::populate_owned(
            &mut conn,
            writer::PopulateOwnedParams {
                root,
                adapter,
                entries: &entries,
                skipped: &[],
                catalog: acdd_code::semantic::typed_facts::SymbolCatalog {
                    files: facts,
                    occurrences: BTreeMap::new(),
                },
                build_inputs: writer::BuildInputs {
                    manifest_digest: registry.digest(),
                    memory_budget: 64 * 1024 * 1024,
                    schema_ready: false,
                },
                staged_payloads: &mut BTreeMap::new(),
                payload_spool_path: None,
            },
            move |_| graph,
        )?;
        Ok(conn)
    }

    pub(crate) fn index_in_memory(files: &[(&str, &str)]) -> Connection {
        let vw = Self::from_files(files);
        let manifests: Vec<_> = files
            .iter()
            .filter(|(path, _)| {
                path.starts_with(".acdd/frameworks/")
                    || languages::dependency_registry::is_dependency_manifest_filename(
                        path.rsplit('/').next().unwrap_or(path),
                    )
            })
            .copied()
            .collect();
        if manifests.is_empty() {
            return vw
                .index_with_registry(FrameworkHarness::bundled_registry())
                .unwrap();
        }
        let harness = FrameworkHarness::from_manifests(&manifests).unwrap();
        vw.index_with_registry(&harness.registry).unwrap()
    }
}
