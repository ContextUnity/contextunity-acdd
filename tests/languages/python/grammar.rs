use super::*;

#[cfg(feature = "lang-python")]
#[test]
fn test_python_ast_extractor() {
    let source = r#"
class ServiceClient:
    """Service client docstring."""
    def __init__(self, host: str):
        self.host = host

    def fetch(self, endpoint: str) -> dict:
        return self._send_request(endpoint)

    def _send_request(self, endpoint: str) -> dict:
        return {"status": "ok"}

def standalone_helper(x: int) -> int:
    return x * 2
"#;
    let facts = ExtractorHarness::for_lang("python")
        .at_path("test.py")
        .extract(source);
    assert!(facts
        .nodes
        .iter()
        .any(|n| n.kind == acdd_index::models::tags::NodeKind::Class && n.name == "ServiceClient"));
    assert!(facts
        .nodes
        .iter()
        .any(|n| n.kind == acdd_index::models::tags::NodeKind::Method && n.name == "fetch"));
    let fetch = facts
        .nodes
        .iter()
        .find(|n| n.name == "fetch")
        .expect("fetch method missing");
    assert_eq!(fetch.details["receiver_type"], "ServiceClient");
    assert!(fetch.details.get("is_method").is_none());
    assert!(fetch.details.get("is_static").is_none());
    assert!(facts
        .nodes
        .iter()
        .any(|n| n.kind == acdd_index::models::tags::NodeKind::Function
            && n.name == "standalone_helper"));

    let cases = [
        ("def run(): pass\nif __name__ == '__main__':\n    run()\n", true),
        ("def run(): pass\nrun = other\nif __name__ == '__main__':\n    run()\n", false),
        ("def run(): pass\nfor run in []: pass\nif __name__ == '__main__':\n    run()\n", false),
        ("def run(): pass\nrun += 1\nif __name__ == '__main__':\n    run()\n", false),
        ("def run(): pass\nrun = lambda: None\nif __name__ == '__main__':\n    run()\n", false),
        ("def run(): pass\ndel run\nif __name__ == '__main__':\n    run()\n", false),
        ("def run(): pass\nfrom other import run\nif __name__ == '__main__':\n    run()\n", false),
        ("if __name__ == '__main__':\n    run()\ndef run(): pass\n", false),
        ("def run(): pass\ndef run(): pass\nif __name__ == '__main__':\n    run()\n", false),
        ("def run(): pass\n", false),
        ("if False:\n    def run(): pass\nif __name__ == '__main__':\n    run()\n", false),
        ("try:\n    def run(): pass\nexcept Exception: pass\nif __name__ == '__main__':\n    run()\n", false),
        ("@identity\ndef run(): pass\nif __name__ == '__main__':\n    run()\n", true),
    ];
    std::thread::scope(|scope| {
        for (source, expected) in cases {
            scope.spawn(move || {
                for _ in 0..3 {
                    let facts = ExtractorHarness::for_lang("python")
                        .at_path("fixture.py")
                        .extract(source);
                    let marked = facts
                        .nodes
                        .iter()
                        .filter(|n| {
                            n.kind == acdd_index::models::tags::NodeKind::Function
                                && n.name == "run"
                                && n.details["entrypoint_base"] == "main"
                        })
                        .count();
                    assert_eq!(marked > 0, expected, "{source}");
                    assert!(ast::extract("fixture.invalid", "unknown-language", "").is_err());
                }
            });
        }
    });
}

#[cfg(feature = "lang-python")]
#[test]
fn test_python_property_setter_and_inline_lambda_classification() {
    use acdd_index::models::tags::NodeKind;

    let source = r#"
from functools import cached_property

class Config:
    def __init__(self):
        self._port = 8080

    @property
    def port(self) -> int:
        return self._port

    @port.setter
    def port(self, value: int) -> None:
        self._port = value

    @cached_property
    def label(self) -> str:
        return "cfg"

    def _private_helper(self) -> int:
        items = [1, 2, 3]
        return sum(map(lambda x: x + 1, items))

def _standalone_helper() -> int:
    fn = lambda y: y * 2
    return fn(2)
"#;
    let facts = ExtractorHarness::for_lang("python")
        .at_path("config.py")
        .extract(source);

    let props: Vec<&str> = facts
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Property)
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(props, vec!["port", "port", "label"]);

    let callables: Vec<(&str, NodeKind)> = facts
        .nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeKind::Function | NodeKind::Method))
        .map(|n| (n.name.as_str(), n.kind))
        .collect();
    assert!(callables.contains(&("_private_helper", NodeKind::Method)));
    assert!(callables.contains(&("_standalone_helper", NodeKind::Function)));
    assert!(
        !callables
            .iter()
            .any(|(name, _)| *name == "port" || *name == "label"),
        "properties must not be classified as callable functions/methods: {callables:?}"
    );
}
