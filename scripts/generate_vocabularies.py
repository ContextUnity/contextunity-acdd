#!/usr/bin/env python3
"""Deterministic offline generator for ACDD language vocabulary SSOT tables.

Generates sorted, deduplicated line-oriented data files under
``crates/acdd-index/vocabularies/`` with pinned upstream source provenance.
Zero network calls and zero runtime language SDK dependencies are required at
``cargo build`` or indexing time.

Usage:
    python3 scripts/generate_vocabularies.py           # write generated tables
    python3 scripts/generate_vocabularies.py --check   # fail on drift
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import sys
import tempfile

REPO_ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = REPO_ROOT / "crates" / "acdd-index" / "vocabularies"

SOURCES = {
    "python": "typeshed stdlib inventory (Python 3.8-3.14 curated union; offline snapshot)",
    "typescript": "TypeScript lib.*.d.ts & Node.js builtins inventory (ES2024/DOM/Node22; offline snapshot)",
    "go": "Go stdlib api inventory (Go 1.24; offline snapshot)",
    "rust": "Rust standard crate roots (std/core/alloc/proc_macro; Rust 1.85)",
    "bash": "POSIX.1-2024 / Bash 5.2 builtins (verified via compgen -b) & standard coreutils CLI",
    "templates": "Django 5.x & Jinja2 3.x standard built-in template filters (offline snapshot)",
}

PYTHON_STDLIB = [
    "__future__", "_thread", "abc", "aifc", "annotationlib", "antigravity",
    "argparse", "array", "ast", "asynchat", "asyncio", "asyncore", "atexit",
    "audioop", "base64", "bdb", "binascii", "binhex", "bisect", "builtins",
    "bz2", "calendar", "cgi", "cgitb", "chunk", "cmath", "cmd", "code",
    "codecs", "codeop", "collections", "colorsys", "compileall", "compression",
    "concurrent", "configparser", "contextlib", "contextvars", "copy",
    "copyreg", "cProfile", "crypt", "csv", "ctypes", "curses", "dataclasses",
    "datetime", "dbm", "decimal", "difflib", "dis", "distutils", "doctest",
    "email", "encodings", "enum", "errno", "faulthandler", "fcntl", "filecmp",
    "fileinput", "fnmatch", "fractions", "ftplib", "functools", "gc", "getopt",
    "getpass", "gettext", "glob", "graphlib", "grp", "gzip", "hashlib",
    "heapq", "hmac", "html", "http", "idlelib", "imaplib", "imghdr", "imp",
    "importlib", "inspect", "io", "ipaddress", "itertools", "json", "keyword",
    "lib2to3", "linecache", "locale", "logging", "lzma", "mailbox", "mailcap",
    "marshal", "math", "mimetypes", "mmap", "modulefinder", "msilib", "msvcrt",
    "multiprocessing", "netrc", "nis", "nntplib", "numbers", "operator",
    "optparse", "os", "ossaudiodev", "parser", "pathlib", "pdb", "pickle",
    "pickletools", "pipes", "pkgutil", "platform", "plistlib", "poplib",
    "posix", "posixpath", "pprint", "profile", "pstats", "pty", "pwd",
    "py_compile", "pyclbr", "pydoc", "queue", "quopri", "random", "re",
    "readline", "reprlib", "resource", "rlcompleter", "runpy", "sched",
    "secrets", "select", "selectors", "shelve", "shlex", "shutil", "signal",
    "site", "smtpd", "smtplib", "sndhdr", "socket", "socketserver", "spwd",
    "sqlite3", "sre_compile", "sre_constants", "sre_parse", "ssl", "stat",
    "statistics", "string", "stringprep", "struct", "subprocess", "sunau",
    "symbol", "symtable", "sys", "sysconfig", "syslog", "tabnanny", "tarfile",
    "telnetlib", "tempfile", "termios", "test", "textwrap", "threading",
    "time", "timeit", "tkinter", "token", "tokenize", "tomllib", "trace",
    "traceback", "tracemalloc", "tty", "turtle", "turtledemo", "types",
    "typing", "unicodedata", "unittest", "urllib", "uu", "uuid", "venv",
    "warnings", "wave", "weakref", "webbrowser", "winreg", "winsound",
    "wsgiref", "xdrlib", "xml", "xmlrpc", "zipapp", "zipfile", "zipimport",
    "zlib", "zoneinfo",
]

PYTHON_BUILTINS = [
    "Annotated", "Any", "ArithmeticError", "AssertionError", "AttributeError",
    "BaseException", "BaseExceptionGroup", "BlockingIOError", "BrokenPipeError",
    "BufferError", "BytesWarning", "Callable", "ChildProcessError",
    "ClassVar", "Concatenate", "ConnectionAbortedError", "ConnectionError",
    "ConnectionRefusedError", "ConnectionResetError", "DeprecationWarning",
    "Dict", "EOFError", "EnvironmentError", "Exception", "ExceptionGroup",
    "FileExistsError", "FileNotFoundError", "Final", "FloatingPointError",
    "FrozenSet", "FutureWarning", "Generator", "GeneratorExit", "Generic",
    "IOError", "ImportError", "ImportWarning", "IndentationError",
    "IndexError", "InterruptedError", "IsADirectoryError", "Iterable",
    "Iterator", "KeyError", "KeyboardInterrupt", "List", "Literal",
    "LookupError", "Mapping", "MemoryError", "ModuleNotFoundError",
    "MutableMapping", "MutableSequence", "MutableSet", "NameError", "Never",
    "NotADirectoryError", "NotImplementedError", "NotRequired", "OSError",
    "Optional", "OverflowError", "Override", "ParamSpec",
    "PendingDeprecationWarning", "PermissionError", "ProcessLookupError",
    "Protocol", "PythonFinalizationError", "ReadOnly", "RecursionError",
    "ReferenceError", "Required",
    "ResourceWarning", "RuntimeError", "RuntimeWarning", "Self", "Sequence",
    "Set", "StopAsyncIteration", "StopIteration", "SyntaxError",
    "SyntaxWarning", "SystemError", "SystemExit", "TabError", "TimeoutError",
    "Tuple", "Type", "TypeAlias", "TypeError", "TypeGuard", "TypeIs",
    "TypeVar", "TypeVarTuple", "UnboundLocalError", "UnicodeDecodeError",
    "UnicodeEncodeError", "UnicodeError", "UnicodeTranslateError",
    "UnicodeWarning", "Union", "Unpack", "UserWarning", "ValueError",
    "Warning", "ZeroDivisionError", "__import__",
    "abs", "aiter", "all", "anext", "any", "ascii", "bin", "bool",
    "breakpoint", "bytearray", "bytes", "callable", "chr", "classmethod",
    "compile", "complex", "delattr", "dict", "dir", "divmod", "enumerate",
    "eval", "exec", "filter", "float", "format", "frozenset", "getattr",
    "globals", "hasattr", "hash", "help", "hex", "id", "input", "int",
    "isinstance", "issubclass", "iter", "len", "list", "locals", "map", "max",
    "memoryview", "min", "next", "object", "oct", "open", "ord", "pow",
    "print", "property", "range", "repr", "reversed", "round", "set",
    "setattr", "slice", "sorted", "staticmethod", "str", "sum", "super",
    "tuple", "type", "vars", "zip",
]

PYTHON_BUILTIN_TYPES = [
    "bool", "bytearray", "bytes", "dict", "float", "frozenset", "int", "list",
    "set", "str", "tuple",
]

PYTHON_BUILTIN_GENERICS = [
    "Dict", "Iterable", "List", "Mapping", "MutableMapping", "Sequence", "Set",
    "Tuple", "Type", "dict", "list", "set", "tuple", "type",
]

_PY_TEXT_BYTES_COMMON = {
    "capitalize", "center", "count", "endswith", "expandtabs", "find", "index",
    "isalnum", "isalpha", "isascii", "isdigit", "islower", "isspace",
    "istitle", "isupper", "join", "ljust", "lower", "lstrip", "maketrans",
    "partition", "removeprefix", "removesuffix", "replace", "rfind", "rindex",
    "rjust", "rpartition", "rsplit", "rstrip", "split", "splitlines",
    "startswith", "strip", "swapcase", "title", "translate", "upper", "zfill",
}
_PY_BYTES = _PY_TEXT_BYTES_COMMON | {"decode", "fromhex", "hex"}
_PY_PURE_PATH = {
    "as_posix", "as_uri", "is_absolute", "is_relative_to", "is_reserved",
    "joinpath", "match", "relative_to", "with_name", "with_stem",
    "with_suffix",
}
_PY_PATH = _PY_PURE_PATH | {
    "absolute", "chmod", "exists", "expanduser", "glob", "hardlink_to",
    "is_block_device", "is_char_device", "is_dir", "is_fifo", "is_file",
    "is_mount", "is_socket", "is_symlink", "iterdir", "lstat", "mkdir", "open",
    "read_bytes", "read_text", "readlink", "rename", "replace", "resolve",
    "rglob", "rmdir", "samefile", "stat", "symlink_to", "touch", "unlink",
    "write_bytes", "write_text",
}
_PY_LOGGER = {
    "addHandler", "critical", "debug", "error", "exception", "fatal",
    "getChild", "getEffectiveLevel", "hasHandlers", "info", "isEnabledFor",
    "log", "removeHandler", "setLevel", "warn", "warning",
}
_PY_DICT = {
    "clear", "copy", "fromkeys", "get", "items", "keys", "pop", "popitem",
    "setdefault", "update", "values",
}
_PY_MAPPING = {"get", "items", "keys", "values"}

PYTHON_MEMBERS: dict[str, set[str]] = {
    "str": _PY_TEXT_BYTES_COMMON | {
        "casefold", "encode", "format", "format_map", "isdecimal",
        "isidentifier", "isnumeric", "isprintable",
    },
    "bytes": _PY_BYTES,
    "bytearray": _PY_BYTES | {
        "append", "clear", "copy", "extend", "insert", "pop", "remove",
        "reverse",
    },
    "list": {
        "append", "clear", "copy", "count", "extend", "index", "insert", "pop",
        "remove", "reverse", "sort",
    },
    "dict": _PY_DICT,
    "Dict": _PY_DICT,
    "MutableMapping": _PY_DICT,
    "Mapping": _PY_MAPPING,
    "pathlib.PurePath": _PY_PURE_PATH,
    "pathlib.PurePosixPath": _PY_PURE_PATH,
    "pathlib.PureWindowsPath": _PY_PURE_PATH,
    "pathlib.Path": _PY_PATH,
    "pathlib.PosixPath": _PY_PATH,
    "pathlib.WindowsPath": _PY_PATH,
    "Logger": _PY_LOGGER,
    "logging.Logger": _PY_LOGGER,
    "LoggerAdapter": _PY_LOGGER | {"process"},
    "logging.LoggerAdapter": _PY_LOGGER | {"process"},
    "ast.NodeVisitor": {"generic_visit", "visit"},
    "ast.NodeTransformer": {"generic_visit", "visit"},
    "http.server.BaseHTTPRequestHandler": {
        "end_headers", "log_error", "log_message", "log_request", "send_error",
        "send_header", "send_response", "send_response_only",
    },
    "sqlite3.Connection": {
        "close", "commit", "cursor", "execute", "executemany", "executescript",
        "interrupt", "rollback", "total_changes",
    },
    "sqlite3.Cursor": {
        "close", "execute", "executemany", "executescript", "fetchall",
        "fetchmany", "fetchone",
    },
    "set": {
        "add", "clear", "copy", "difference", "difference_update", "discard",
        "intersection", "intersection_update", "isdisjoint", "issubset",
        "issuperset", "pop", "remove", "symmetric_difference",
        "symmetric_difference_update", "union", "update",
    },
    "frozenset": {
        "copy", "difference", "intersection", "isdisjoint", "issubset",
        "issuperset", "symmetric_difference", "union",
    },
    "tuple": {"count", "index"},
    "int": {
        "as_integer_ratio", "bit_count", "bit_length", "conjugate",
        "from_bytes", "to_bytes",
    },
    "float": {
        "as_integer_ratio", "conjugate", "fromhex", "hex", "is_integer",
    },
}

PYTHON_STDLIB_CLASSES = [
    ("abc", "ABC", "abc.ABC"),
    ("abc", "ABCMeta", "abc.ABCMeta"),
    ("collections", "ChainMap", "collections.ChainMap"),
    ("collections", "Counter", "collections.Counter"),
    ("collections", "OrderedDict", "collections.OrderedDict"),
    ("collections", "defaultdict", "collections.defaultdict"),
    ("collections", "deque", "collections.deque"),
    ("enum", "Enum", "enum.Enum"),
    ("enum", "Flag", "enum.Flag"),
    ("enum", "IntEnum", "enum.IntEnum"),
    ("enum", "IntFlag", "enum.IntFlag"),
    ("enum", "StrEnum", "enum.StrEnum"),
    ("logging", "Logger", "logging.Logger"),
    ("logging", "LoggerAdapter", "logging.LoggerAdapter"),
    ("pathlib", "Path", "pathlib.Path"),
    ("pathlib", "PosixPath", "pathlib.PosixPath"),
    ("pathlib", "PurePath", "pathlib.PurePath"),
    ("pathlib", "PurePosixPath", "pathlib.PurePosixPath"),
    ("pathlib", "PureWindowsPath", "pathlib.PureWindowsPath"),
    ("pathlib", "WindowsPath", "pathlib.WindowsPath"),
    ("sqlite3", "Connection", "sqlite3.Connection"),
    ("sqlite3", "Cursor", "sqlite3.Cursor"),
    ("unittest", "TestCase", "unittest.TestCase"),
]

PYTHON_STDLIB_FACTORIES = [
    ("collections", "namedtuple", "tuple"),
    ("dataclasses", "make_dataclass", "type"),
    ("logging", "LoggerAdapter", "logging.LoggerAdapter"),
    ("logging", "getLogger", "logging.Logger"),
    ("pathlib", "Path", "pathlib.Path"),
    ("pathlib", "PosixPath", "pathlib.PosixPath"),
    ("pathlib", "PurePath", "pathlib.PurePath"),
    ("pathlib", "PurePosixPath", "pathlib.PurePosixPath"),
    ("pathlib", "PureWindowsPath", "pathlib.PureWindowsPath"),
    ("pathlib", "WindowsPath", "pathlib.WindowsPath"),
    ("sqlite3", "connect", "sqlite3.Connection"),
]

TS_STDLIB = [
    "assert", "assert/strict", "async_hooks", "buffer", "child_process",
    "cluster", "console", "constants", "crypto", "dgram",
    "diagnostics_channel", "dns", "dns/promises", "domain", "events", "fs",
    "fs/promises", "http", "http2", "https", "inspector", "inspector/promises",
    "module", "net", "node:sea", "node:sqlite", "node:test",
    "node:test/reporters", "os", "path", "path/posix", "path/win32",
    "perf_hooks", "process", "punycode", "querystring", "readline",
    "readline/promises", "repl", "stream", "stream/consumers",
    "stream/promises", "stream/web", "string_decoder", "sys", "timers",
    "timers/promises", "tls", "trace_events", "tty", "url", "util",
    "util/types", "v8", "vm", "wasi", "worker_threads", "zlib",
]

TS_DOM_GLOBALS = [
    "AbortController", "AbortSignal", "Blob", "CSSStyleDeclaration",
    "ChildNode", "Clipboard", "ClipboardEvent", "Crypto", "CustomEvent",
    "DOMRect", "DOMStringMap", "DOMTokenList", "Document", "DocumentFragment",
    "DragEvent", "Element", "Event", "EventSource", "EventTarget", "File",
    "FileReader", "FocusEvent", "FormData", "HTMLAnchorElement",
    "HTMLAudioElement", "HTMLBodyElement", "HTMLButtonElement",
    "HTMLCanvasElement", "HTMLCollection", "HTMLCollectionOf",
    "HTMLDivElement", "HTMLElement", "HTMLFieldSetElement", "HTMLFormElement",
    "HTMLHeadElement", "HTMLHeadingElement", "HTMLHtmlElement",
    "HTMLIFrameElement", "HTMLImageElement", "HTMLInputElement",
    "HTMLLIElement", "HTMLLabelElement", "HTMLLinkElement", "HTMLMetaElement",
    "HTMLOListElement", "HTMLOptionElement", "HTMLParagraphElement",
    "HTMLPreElement", "HTMLScriptElement", "HTMLSelectElement",
    "HTMLSpanElement", "HTMLStyleElement", "HTMLTableCellElement",
    "HTMLTableElement", "HTMLTableRowElement", "HTMLTextAreaElement",
    "HTMLUListElement", "HTMLVideoElement", "Headers", "History",
    "IntersectionObserver", "KeyboardEvent", "Location", "MouseEvent",
    "MutationObserver", "Navigator", "Node", "NodeList", "NodeListOf",
    "ParentNode", "Performance", "ReadableStream",
    "ReadableStreamDefaultReader", "Request", "ResizeObserver", "Response",
    "SVGCircleElement", "SVGElement", "SVGGElement", "SVGLineElement",
    "SVGPathElement", "SVGPolygonElement", "SVGRectElement", "SVGSVGElement",
    "SVGTextElement", "Storage", "SubtleCrypto", "TextDecoder", "TextEncoder",
    "URL", "URLSearchParams", "WebSocket", "Window", "XMLHttpRequest",
    "crypto", "document", "history", "location", "navigator", "performance",
    "window",
]

TS_BUILTINS = sorted(set(TS_DOM_GLOBALS) | {
    "AggregateError", "Array", "Array.from", "Array.isArray", "Array.of",
    "BigInt", "Boolean", "Buffer", "Buffer.alloc", "Buffer.concat",
    "Buffer.from", "Buffer.isBuffer", "CSS", "CSS.escape", "Date", "Date.now",
    "Error", "EvalError", "Exclude", "Extract", "Function", "InstanceType",
    "JSON", "JSON.parse", "JSON.stringify", "Map", "Math", "Math.abs",
    "Math.ceil", "Math.floor", "Math.max", "Math.min", "Math.pow",
    "Math.random", "Math.round", "Math.sign", "Math.sqrt", "Math.trunc",
    "NonNullable", "Number", "Number.isFinite", "Number.isInteger",
    "Number.isNaN", "Number.isSafeInteger", "Number.parseFloat",
    "Number.parseInt", "Object", "Object.assign", "Object.create",
    "Object.defineProperties", "Object.defineProperty", "Object.entries",
    "Object.freeze", "Object.fromEntries", "Object.getOwnPropertyDescriptor",
    "Object.getOwnPropertyDescriptors", "Object.getOwnPropertyNames",
    "Object.getOwnPropertySymbols", "Object.getPrototypeOf", "Object.hasOwn",
    "Object.is", "Object.keys", "Object.seal", "Object.values", "Omit",
    "Partial", "Pick", "Promise", "Promise.all", "Promise.allSettled",
    "Promise.any", "Promise.race", "Promise.reject", "Promise.resolve",
    "RangeError", "Readonly", "Record", "ReferenceError", "Reflect",
    "Reflect.apply", "Reflect.construct", "Reflect.defineProperty",
    "Reflect.deleteProperty", "Reflect.get", "Reflect.getOwnPropertyDescriptor",
    "Reflect.getPrototypeOf", "Reflect.has", "Reflect.isExtensible",
    "Reflect.ownKeys", "Reflect.preventExtensions", "Reflect.set",
    "Reflect.setPrototypeOf", "RegExp", "Required", "ReturnType", "Set",
    "String", "Symbol", "SyntaxError", "TypeError", "URIError", "Uint8Array",
    "WeakMap", "WeakSet", "__dirname", "__filename", "alert", "any", "boolean", "clearImmediate", "clearInterval", "clearTimeout",
    "confirm", "console.debug", "console.error", "console.info", "console.log",
    "console.table", "console.trace", "console.warn",
    "crypto.getRandomValues", "crypto.randomUUID", "decodeURI",
    "decodeURIComponent", "document.addEventListener",
    "document.createElement", "document.createTextNode",
    "document.getElementById", "document.getElementsByClassName",
    "document.getElementsByTagName", "document.querySelector",
    "document.querySelectorAll", "document.removeEventListener", "encodeURI",
    "encodeURIComponent", "exports", "fetch", "getComputedStyle", "global",
    "globalThis", "localStorage.clear", "localStorage.getItem",
    "localStorage.removeItem", "localStorage.setItem", "module", "never",
    "null", "number", "parseFloat", "parseInt", "process", "process.cwd",
    "process.env", "process.nextTick", "prompt", "queueMicrotask", "require",
    "sessionStorage.clear", "sessionStorage.getItem",
    "sessionStorage.removeItem", "sessionStorage.setItem", "setImmediate",
    "setInterval", "setTimeout", "string", "structuredClone", "undefined",
    "unknown", "void", "window.addEventListener",
    "window.cancelAnimationFrame", "window.clearInterval",
    "window.clearTimeout", "window.dispatchEvent",
    "window.removeEventListener", "window.requestAnimationFrame",
    "window.setInterval", "window.setTimeout",
})

TS_BUILTIN_TYPES = sorted(set(TS_DOM_GLOBALS) | {
    "Array", "Boolean", "Map", "Number", "Object", "Set", "String", "boolean",
    "number", "string",
})

_TS_STRING = {
    "at", "charAt", "charCodeAt", "codePointAt", "concat", "endsWith",
    "includes", "indexOf", "lastIndexOf", "match", "matchAll", "normalize",
    "padEnd", "padStart", "repeat", "replace", "replaceAll", "search", "slice",
    "split", "startsWith", "substring", "toLowerCase", "toUpperCase", "trim",
    "trimEnd", "trimStart",
}
TS_MEMBERS: dict[str, set[str]] = {
    "Array": {
        "at", "concat", "copyWithin", "entries", "every", "fill", "filter",
        "find", "findIndex", "findLast", "findLastIndex", "flat", "flatMap",
        "forEach", "includes", "indexOf", "join", "keys", "lastIndexOf", "map",
        "pop", "push", "reduce", "reduceRight", "reverse", "shift", "slice",
        "some", "sort", "splice", "unshift", "values",
    },
    "Map": {
        "clear", "delete", "entries", "forEach", "get", "has", "keys", "set",
        "values",
    },
    "Set": {
        "add", "clear", "delete", "entries", "forEach", "has", "keys",
        "values",
    },
    "String": _TS_STRING,
    "Web.Response": {
        "arrayBuffer", "blob", "clone", "formData", "json", "text",
    },
    "string": _TS_STRING,
}

GO_STDLIB = [
    "archive", "archive/tar", "archive/zip", "bufio", "bytes", "cmp",
    "compress", "compress/bzip2", "compress/flate", "compress/gzip",
    "compress/lzw", "compress/zlib", "container", "container/heap",
    "container/list", "container/ring", "context", "crypto", "crypto/aes",
    "crypto/cipher", "crypto/ecdsa", "crypto/ed25519", "crypto/elliptic",
    "crypto/hmac", "crypto/md5", "crypto/rand", "crypto/rc4", "crypto/rsa",
    "crypto/sha1", "crypto/sha256", "crypto/sha512", "crypto/subtle",
    "crypto/tls", "crypto/x509", "database", "database/sql",
    "database/sql/driver", "debug", "debug/dwarf", "debug/elf", "debug/macho",
    "debug/pe", "embed", "encoding", "encoding/ascii85", "encoding/asn1",
    "encoding/base32", "encoding/base64", "encoding/binary", "encoding/csv",
    "encoding/gob", "encoding/hex", "encoding/json", "encoding/pem",
    "encoding/xml", "errors", "expvar", "flag", "fmt", "go", "go/ast",
    "go/build", "go/constant", "go/doc", "go/format", "go/importer",
    "go/parser", "go/printer", "go/scanner", "go/token", "go/types", "hash",
    "hash/adler32", "hash/crc32", "hash/crc64", "hash/fnv", "hash/maphash",
    "html", "html/template", "image", "image/color", "image/draw",
    "image/gif", "image/jpeg", "image/png", "index", "index/suffixarray", "io",
    "io/fs", "io/ioutil", "iter", "log", "log/slog", "log/syslog", "maps",
    "math", "math/big", "math/bits", "math/cmplx", "math/rand", "math/rand/v2",
    "mime", "mime/multipart", "mime/quotedprintable", "net", "net/http",
    "net/http/cgi", "net/http/cookiejar", "net/http/fcgi", "net/http/httptest",
    "net/http/httptrace", "net/http/httputil", "net/http/pprof", "net/mail",
    "net/netip", "net/rpc", "net/smtp", "net/textproto", "net/url", "os",
    "os/exec", "os/signal", "os/user", "path", "path/filepath", "plugin",
    "reflect", "regexp", "regexp/syntax", "runtime", "runtime/cgo",
    "runtime/debug", "runtime/metrics", "runtime/pprof", "runtime/race",
    "runtime/trace", "slices", "sort", "strconv", "strings", "sync",
    "sync/atomic", "syscall", "testing", "testing/fstest", "testing/iotest",
    "testing/quick", "testing/slogtest", "text", "text/scanner",
    "text/tabwriter", "text/template", "time", "unicode", "unicode/utf16",
    "unicode/utf8", "unique", "unsafe", "weak",
]

GO_BUILTINS = [
    "append", "cap", "clear", "close", "complex", "copy", "delete", "imag",
    "len", "make", "max", "min", "new", "panic", "print", "println", "real",
    "recover",
]

RUST_STDLIB = ["alloc", "core", "proc_macro", "std"]

RUST_BUILTINS = [
    "Borrow", "BorrowMut", "Copy", "DoubleEndedIterator", "Drop", "Eq", "Err",
    "ExactSizeIterator", "Extend", "Fn", "FnMut", "FnOnce", "FromIterator",
    "Hash", "IntoIterator", "None", "Ok", "Ord", "PartialEq", "PartialOrd",
    "Send", "Sized", "Some", "Sync", "TryFrom", "TryInto", "Unpin", "drop",
]

RUST_MEMBERS: dict[str, set[str]] = {
    "Slice": {"into_iter", "iter"},
    "str": {
        "as_bytes", "bytes", "char_indices", "chars", "contains", "ends_with",
        "eq_ignore_ascii_case", "is_ascii", "is_empty", "len", "rsplit_once",
        "split", "split_once", "split_whitespace", "starts_with", "trim",
        "trim_end", "trim_start",
    },
}

BASH_BUILTINS = [
    ".", ":", "[", "[[", "alias", "awk", "basename", "bg", "bind", "break",
    "builtin", "caller", "cat", "cd", "chmod", "chown", "cksum", "command",
    "compgen", "complete", "compopt", "continue", "cp", "cut", "date",
    "declare", "diff", "dirname", "dirs", "disown", "echo", "enable", "env",
    "eval", "exec", "exit", "export", "false", "fc", "fg", "find", "getopts",
    "grep", "gzip", "hash", "head", "help", "history", "jobs", "kill", "let",
    "ln", "local", "logout", "ls", "mapfile", "mkdir", "mktemp", "mv", "paste",
    "popd", "printf", "pushd", "pwd", "read", "readarray", "readlink",
    "readonly", "realpath", "return", "rm", "sed", "set", "shift", "shopt",
    "sleep", "sort", "source", "stat", "suspend", "tail", "tar", "tee", "test",
    "times", "touch", "tr", "trap", "true", "type", "typeset", "ulimit",
    "umask", "unalias", "uniq", "unset", "wait", "wc", "xargs",
]

TEMPLATE_FILTERS_BY_ENGINE: dict[str, set[str]] = {
    "django": {
        "add", "addslashes", "capfirst", "center", "cut", "date", "default",
        "default_if_none", "dictsort", "dictsortreversed", "divisibleby",
        "escape", "escapejs", "escapeseq", "filesizeformat", "first",
        "floatformat", "force_escape", "get_digit", "iriencode", "join",
        "json_script", "last", "length", "length_is", "linebreaks",
        "linebreaksbr", "linenumbers", "ljust", "lower", "make_list",
        "phone2numeric", "pluralize", "random", "rjust", "safe", "safeseq",
        "slice", "slugify", "stringformat", "striptags", "time", "timesince",
        "timeuntil", "title", "truncatechars", "truncatechars_html",
        "truncatewords", "truncatewords_html", "unordered_list", "upper",
        "urlencode", "urlize", "urlizetrunc", "wordcount", "wordwrap", "yesno",
    },
    "jinja2": {
        "abs", "attr", "batch", "capitalize", "center", "d", "default",
        "dictsort", "e", "escape", "escapeseq", "filesizeformat", "first",
        "float", "forceescape", "format", "groupby", "indent", "int", "items",
        "join", "last", "length", "list", "lower", "map", "max", "min",
        "pprint", "random", "reject", "rejectattr", "replace", "reverse",
        "round", "safe", "select", "selectattr", "slice", "sort", "string",
        "striptags", "sum", "title", "tojson", "trim", "truncate", "unique",
        "upper", "urlencode", "urlize", "wordcount", "wordwrap", "xmlattr",
    },
}


def _render_list(source: str, values: list[str]) -> str:
    items = sorted(set(values))
    return f"# source: {source}\n" + "\n".join(items) + "\n"


def _render_members(source: str, table: dict[str, set[str]]) -> str:
    rows = sorted(
        f"{receiver}\t{member}"
        for receiver, members in table.items()
        for member in members
    )
    return f"# source: {source}\n" + "\n".join(rows) + "\n"


def _render_triples(source: str, rows: list[tuple[str, str, str]]) -> str:
    items = sorted(set(f"{a}\t{b}\t{c}" for a, b, c in rows))
    return f"# source: {source}\n" + "\n".join(items) + "\n"


def build_outputs() -> dict[str, str]:
    return {
        "python_stdlib.txt": _render_list(SOURCES["python"], PYTHON_STDLIB),
        "python_builtins.txt": _render_list(SOURCES["python"], PYTHON_BUILTINS),
        "python_builtin_types.txt": _render_list(SOURCES["python"], PYTHON_BUILTIN_TYPES),
        "python_builtin_generics.txt": _render_list(SOURCES["python"], PYTHON_BUILTIN_GENERICS),
        "python_members.tsv": _render_members(SOURCES["python"], PYTHON_MEMBERS),
        "python_stdlib_classes.tsv": _render_triples(SOURCES["python"], PYTHON_STDLIB_CLASSES),
        "python_stdlib_factories.tsv": _render_triples(SOURCES["python"], PYTHON_STDLIB_FACTORIES),
        "typescript_stdlib.txt": _render_list(SOURCES["typescript"], TS_STDLIB),
        "typescript_dom_globals.txt": _render_list(SOURCES["typescript"], TS_DOM_GLOBALS),
        "typescript_builtins.txt": _render_list(SOURCES["typescript"], TS_BUILTINS),
        "typescript_builtin_types.txt": _render_list(SOURCES["typescript"], TS_BUILTIN_TYPES),
        "typescript_members.tsv": _render_members(SOURCES["typescript"], TS_MEMBERS),
        "go_stdlib.txt": _render_list(SOURCES["go"], GO_STDLIB),
        "go_builtins.txt": _render_list(SOURCES["go"], GO_BUILTINS),
        "rust_stdlib.txt": _render_list(SOURCES["rust"], RUST_STDLIB),
        "rust_builtins.txt": _render_list(SOURCES["rust"], RUST_BUILTINS),
        "rust_members.tsv": _render_members(SOURCES["rust"], RUST_MEMBERS),
        "bash_builtins.txt": _render_list(SOURCES["bash"], BASH_BUILTINS),
        "template_filters.tsv": _render_members(SOURCES["templates"], TEMPLATE_FILTERS_BY_ENGINE),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify checked-in tables match generator output")
    args = parser.parse_args()

    outputs = build_outputs()
    if args.check:
        drifted = []
        for name, expected in sorted(outputs.items()):
            path = OUT_DIR / name
            if not path.is_file() or path.read_text(encoding="utf-8") != expected:
                drifted.append(name)
        if drifted:
            print(f"vocabulary drift detected: {', '.join(drifted)}", file=sys.stderr)
            return 1
        print(f"vocabularies up to date ({len(outputs)} files)")
        return 0

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    for name, content in sorted(outputs.items()):
        target = OUT_DIR / name
        with tempfile.NamedTemporaryFile(
            mode="w", encoding="utf-8", newline="\n", dir=OUT_DIR, delete=False
        ) as tmp:
            tmp.write(content)
            tmp_path = Path(tmp.name)
        os.replace(tmp_path, target)
    print(f"generated {len(outputs)} vocabulary files in {OUT_DIR}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
