//! Node.js builtin modules and JS/TS global, builtin-type, and builtin-member vocabulary.

use super::dom::receivers::browser_global_type;

pub(super) fn is_stdlib_module(module: &str) -> bool {
    const NODE_BUILTINS: &[&str] = &[
        "assert",
        "assert/strict",
        "async_hooks",
        "buffer",
        "child_process",
        "cluster",
        "console",
        "constants",
        "crypto",
        "dgram",
        "diagnostics_channel",
        "dns",
        "dns/promises",
        "domain",
        "events",
        "fs",
        "fs/promises",
        "http",
        "http2",
        "https",
        "inspector",
        "inspector/promises",
        "module",
        "net",
        "os",
        "path",
        "path/posix",
        "path/win32",
        "perf_hooks",
        "process",
        "punycode",
        "querystring",
        "readline",
        "readline/promises",
        "repl",
        "stream",
        "stream/consumers",
        "stream/promises",
        "stream/web",
        "string_decoder",
        "sys",
        "timers",
        "timers/promises",
        "tls",
        "trace_events",
        "tty",
        "url",
        "util",
        "util/types",
        "v8",
        "vm",
        "wasi",
        "worker_threads",
        "zlib",
        "test",
        "test/reporters",
    ];
    module.starts_with("node:") || NODE_BUILTINS.contains(&module)
}

pub(super) fn is_builtin(symbol: &str) -> bool {
    if browser_global_type(symbol) {
        return true;
    }
    if matches!(
        symbol,
        "Object.assign"
            | "Object.hasOwn"
            | "Object.defineProperty"
            | "Object.defineProperties"
            | "Object.keys"
            | "Object.values"
            | "Object.entries"
            | "Object.fromEntries"
            | "Object.create"
            | "Object.freeze"
            | "Object.seal"
            | "Object.getPrototypeOf"
            | "Object.getOwnPropertyDescriptor"
            | "Object.getOwnPropertyDescriptors"
            | "Object.getOwnPropertyNames"
            | "Object.getOwnPropertySymbols"
            | "Object.is"
            | "Number.isFinite"
            | "Number.isNaN"
            | "Number.isInteger"
            | "Number.isSafeInteger"
            | "Number.parseInt"
            | "Number.parseFloat"
            | "Reflect.apply"
            | "Reflect.construct"
            | "Reflect.defineProperty"
            | "Reflect.deleteProperty"
            | "Reflect.get"
            | "Reflect.getOwnPropertyDescriptor"
            | "Reflect.getPrototypeOf"
            | "Reflect.has"
            | "Reflect.isExtensible"
            | "Reflect.ownKeys"
            | "Reflect.preventExtensions"
            | "Reflect.set"
            | "Reflect.setPrototypeOf"
            | "crypto.getRandomValues"
            | "crypto.randomUUID"
            | "Promise.all"
            | "Date.now"
            | "CSS.escape"
            | "JSON.parse"
            | "JSON.stringify"
            | "Math.abs"
            | "Math.ceil"
            | "Math.floor"
            | "Math.round"
            | "Math.max"
            | "Math.min"
            | "Math.pow"
            | "Math.sqrt"
            | "Math.trunc"
            | "Math.random"
            | "Math.sign"
            | "console.log"
            | "console.error"
            | "console.warn"
            | "console.info"
            | "console.debug"
            | "console.trace"
            | "console.table"
            | "Buffer.from"
            | "Buffer.alloc"
            | "Buffer.concat"
            | "Buffer.isBuffer"
            | "process.env"
            | "process.cwd"
            | "process.nextTick"
            | "document.querySelector"
            | "document.querySelectorAll"
            | "document.getElementById"
            | "document.getElementsByClassName"
            | "document.getElementsByTagName"
            | "document.createElement"
            | "document.createTextNode"
            | "document.addEventListener"
            | "document.removeEventListener"
            | "window.addEventListener"
            | "window.removeEventListener"
            | "window.dispatchEvent"
            | "window.setTimeout"
            | "window.clearTimeout"
            | "window.setInterval"
            | "window.clearInterval"
            | "window.requestAnimationFrame"
            | "window.cancelAnimationFrame"
            | "localStorage.getItem"
            | "localStorage.setItem"
            | "localStorage.removeItem"
            | "localStorage.clear"
            | "sessionStorage.getItem"
            | "sessionStorage.setItem"
            | "sessionStorage.removeItem"
            | "sessionStorage.clear"
            | "Array.isArray"
            | "Array.from"
            | "Array.of"
            | "getComputedStyle"
    ) {
        return true;
    }
    matches!(
        symbol,
        "parseInt"
            | "parseFloat"
            | "encodeURIComponent"
            | "fetch"
            | "alert"
            | "confirm"
            | "prompt"
            | "String"
            | "Number"
            | "Reflect"
            | "crypto"
            | "Boolean"
            | "setTimeout"
            | "clearTimeout"
            | "setInterval"
            | "clearInterval"
            | "string"
            | "number"
            | "boolean"
            | "any"
            | "unknown"
            | "never"
            | "void"
            | "undefined"
            | "null"
            | "Promise"
            | "Date"
            | "CSS"
            | "Array"
            | "Record"
            | "Map"
            | "Set"
            | "Object"
            | "Function"
            | "Symbol"
            | "Error"
            | "Uint8Array"
            | "Partial"
            | "Required"
            | "Readonly"
            | "Pick"
            | "Omit"
            | "Exclude"
            | "Extract"
            | "NonNullable"
            | "ReturnType"
            | "InstanceType"
            | "Buffer"
            | "__dirname"
            | "__filename"
            | "clearImmediate"
            | "exports"
            | "global"
            | "globalThis"
            | "module"
            | "process"
            | "require"
            | "setImmediate"
    )
}

pub(super) fn is_builtin_type(name: &str) -> bool {
    if browser_global_type(name) {
        return true;
    }
    matches!(
        name,
        "string"
            | "number"
            | "boolean"
            | "String"
            | "Number"
            | "Boolean"
            | "Array"
            | "Map"
            | "Set"
            | "Object"
    )
}

pub(super) fn is_builtin_member(receiver: &str, member: &str) -> bool {
    match receiver {
        "Web.Response" => matches!(
            member,
            "json" | "text" | "arrayBuffer" | "blob" | "formData" | "clone"
        ),
        "string" | "String" => matches!(
            member,
            "charAt"
                | "charCodeAt"
                | "codePointAt"
                | "concat"
                | "endsWith"
                | "includes"
                | "indexOf"
                | "lastIndexOf"
                | "match"
                | "matchAll"
                | "normalize"
                | "padEnd"
                | "padStart"
                | "repeat"
                | "replace"
                | "replaceAll"
                | "search"
                | "slice"
                | "split"
                | "startsWith"
                | "substring"
                | "toLowerCase"
                | "toUpperCase"
                | "trim"
                | "trimEnd"
                | "trimStart"
                | "at"
        ),
        "Array" => matches!(
            member,
            "at" | "concat"
                | "copyWithin"
                | "entries"
                | "every"
                | "fill"
                | "filter"
                | "find"
                | "findIndex"
                | "findLast"
                | "findLastIndex"
                | "flat"
                | "flatMap"
                | "forEach"
                | "includes"
                | "indexOf"
                | "join"
                | "keys"
                | "lastIndexOf"
                | "map"
                | "pop"
                | "push"
                | "reduce"
                | "reduceRight"
                | "reverse"
                | "shift"
                | "slice"
                | "some"
                | "sort"
                | "splice"
                | "unshift"
                | "values"
        ),
        "Map" => matches!(
            member,
            "clear" | "delete" | "entries" | "forEach" | "get" | "has" | "keys" | "set" | "values"
        ),
        "Set" => matches!(
            member,
            "add" | "clear" | "delete" | "entries" | "forEach" | "has" | "keys" | "values"
        ),
        _ => false,
    }
}
