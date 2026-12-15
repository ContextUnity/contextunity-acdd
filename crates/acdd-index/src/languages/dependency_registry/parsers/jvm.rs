use super::super::parser::{Ecosystem, ManifestParser, ParsedManifest};

/// Parser for JVM build manifests (`pom.xml`, `build.gradle`, `build.gradle.kts`).
pub(crate) struct JvmParser;

/// Shared JVM manifest parser instance.
pub(crate) static JVM_PARSER: JvmParser = JvmParser;

impl ManifestParser for JvmParser {
    fn ecosystem(&self) -> Ecosystem {
        Ecosystem::Jvm
    }

    fn filenames(&self) -> &'static [&'static str] {
        &["pom.xml", "build.gradle", "build.gradle.kts"]
    }

    fn parse(&self, filename: &str, content: &str) -> ParsedManifest {
        let mut parsed = ParsedManifest::new(Ecosystem::Jvm);
        parsed.extend_dependencies(crate::languages::build_manifest::dependencies(
            filename, content,
        ));
        parsed
    }
}
