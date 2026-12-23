//! `INV-EXTERNAL-PROVENANCE-FAIL-CLOSED`: provenance survives qualifiers, constructors, and open
//! hierarchies, while closed workspace hierarchies keep `no_verified_method`.

use super::*;

const PYTHON: &str = "\
from typing import ClassVar, Final, TYPE_CHECKING
import aiohttp
import requests
from ext import Base as ExtBase
if TYPE_CHECKING:
    from ext.managers import Manager

class Closed:
    def go(self):
        self.closed_miss()

class Open(ExtBase):
    def go(self):
        self.open_miss()

class Mixed(Closed, ExtBase):
    def go(self):
        self.mixed_miss()
        self.closed_miss_is_open()
        self.go()

class Client:
    session: ClassVar[requests.Session]
    nested: ClassVar[Final[requests.Session]]
    built: Final = requests.Session()
    if TYPE_CHECKING:
        objects: ClassVar[Manager]
    def __init__(self):
        self.plain = requests.Session()
    def go(self):
        self.session.a()
        self.nested.b()
        self.built.c()
        self.objects.d()
        self.plain.e()

class Shared:
    def shared(self):
        pass

class ShadowOpen(ExtBase, Shared):
    def go(self):
        self.shared()

async def awaited():
    reply = await aiohttp.request('u')
    reply.boom()
";

/// Standard-library bases are closed only where the vocabulary enumerates their members.
const STDLIB_BASES: &str = "\
import argparse
import logging
import threading
from html.parser import HTMLParser

class Closed:
    def closed_method(self): pass

class Worker(threading.Thread):
    def go(self):
        self.start()
        self.join()

class Handler(logging.Handler):
    def go(self): self.format()

class Cli(argparse.ArgumentParser):
    def go(self): self.add_argument()

class Parser(HTMLParser):
    def go(self): self.feed()

class ShadowStdlib(threading.Thread, Closed):
    def go(self): self.closed_method()

class Enumerated(logging.LoggerAdapter):
    def go(self): self.invented()
";

/// A workspace declaration named like a qualifier is a type, not a wrapper.
const SHADOWED: &str = "\
class Final:
    def wrap(self):
        pass

class Holder:
    item: Final
    def go(self):
        self.item.wrap()
";

const JAVASCRIPT: &str = "\
const { EventEmitter } = require('events');
class Closed { go() { this.closedMiss(); } }
class Open extends EventEmitter { go() { this.openMiss(); } }
class Child extends Open { run() { this.childMiss(); this.go(); } }
const { Client } = require('ext-lib');
const made = new Client();
async function chained() {
    made.chain().next();
    const reply = await made.fetch();
    reply.body();
    made.on('x', (event) => event.stop());
}
";

const NAMESPACE_BASE: &str = "\
const events = require('events');
class Open extends events.EventEmitter { go() { this.namespaceMiss(); } }
";

const TYPESCRIPT: &str = "\
import { Session } from 'ext-lib';
class Holder {
    s: Readonly<Session>;
    go() { this.s.open(); }
}
";

/// Homonyms keep an unproven receiver from classifying through name absence alone.
const HOMONYMS: &str = "\
class Homonyms { exportedUse() {} use() {} send() {} }
";

const COMMONJS_EXPORT: &str = "\
const { Client } = require('ext-lib');
module.exports = new Client();
";

const COMMONJS_USE: &str = "\
const shared = require('./export');
const lib = require('ext-lib');
shared.exportedUse();
lib.create().use();
function listen() { lib.on('x', (req, res) => res.send()); }
";

const CALLBACKS: &str = "\
import ext

class Homonyms:
    def decode(self): pass
    def stop(self): pass
    def reply(self): pass
    def halt(self): pass

session = ext.Session()

def register():
    session.on('data', lambda chunk: chunk.decode())
    ext.on(lambda event: event.stop())
    session.route(lambda request, response: response.reply())

def register_local():
    local = ext.Session()
    local.on(lambda signal: signal.halt())
";

#[test]
fn external_provenance_matrix() {
    let (_workspace, db) = build_workspace(&[
        ("open.py", PYTHON),
        ("stdlib.py", STDLIB_BASES),
        ("shadowed.py", SHADOWED),
        ("open.js", JAVASCRIPT),
        ("namespace.js", NAMESPACE_BASE),
        ("types.ts", TYPESCRIPT),
        ("homonyms.js", HOMONYMS),
        ("export.js", COMMONJS_EXPORT),
        ("use.js", COMMONJS_USE),
        ("callbacks.py", CALLBACKS),
    ]);
    // (path, expression, reason, external provider)
    for (path, expression, reason, provider) in [
        ("open.py", "self.closed_miss", "no_verified_method", ""),
        ("open.py", "self.open_miss", "no_workspace_method", ""),
        ("open.py", "self.mixed_miss", "no_workspace_method", ""),
        ("open.py", "self.go", "unclassified", ""),
        (
            "open.py",
            "self.session.a",
            "external_import_call",
            "requests",
        ),
        (
            "open.py",
            "self.nested.b",
            "external_import_call",
            "requests",
        ),
        (
            "open.py",
            "self.built.c",
            "external_import_call",
            "requests",
        ),
        (
            "open.py",
            "self.objects.d",
            "external_import_call",
            "ext.managers",
        ),
        (
            "open.py",
            "self.plain.e",
            "external_import_call",
            "requests",
        ),
        ("stdlib.py", "self.start", "no_workspace_method", ""),
        ("stdlib.py", "self.join", "no_workspace_method", ""),
        ("stdlib.py", "self.format", "no_workspace_method", ""),
        ("stdlib.py", "self.add_argument", "no_workspace_method", ""),
        ("stdlib.py", "self.feed", "no_workspace_method", ""),
        ("stdlib.py", "self.closed_method", "no_workspace_method", ""),
        ("stdlib.py", "self.invented", "no_verified_method", ""),
        ("shadowed.py", "self.item.wrap", "unclassified", ""),
        ("open.js", "this.closedMiss", "no_verified_method", ""),
        ("open.js", "this.openMiss", "no_workspace_method", ""),
        ("open.js", "this.childMiss", "no_workspace_method", ""),
        ("open.js", "this.go", "unclassified", ""),
        (
            "namespace.js",
            "this.namespaceMiss",
            "no_workspace_method",
            "",
        ),
        ("types.ts", "this.s.open", "external_import_call", "ext-lib"),
        ("open.py", "reply.boom", "external_import_call", "aiohttp"),
        (
            "open.js",
            "made.chain().next",
            "external_import_call",
            "ext-lib",
        ),
        ("open.js", "reply.body", "external_import_call", "ext-lib"),
        ("open.js", "event.stop", "external_import_call", "ext-lib"),
        ("open.py", "self.shared", "no_workspace_method", ""),
        (
            "use.js",
            "shared.exportedUse",
            "external_import_call",
            "ext-lib",
        ),
        (
            "use.js",
            "lib.create().use",
            "external_import_call",
            "ext-lib",
        ),
        ("use.js", "res.send", "external_import_call", "ext-lib"),
        (
            "callbacks.py",
            "chunk.decode",
            "external_import_call",
            "ext",
        ),
        ("callbacks.py", "event.stop", "external_import_call", "ext"),
        (
            "callbacks.py",
            "response.reply",
            "external_import_call",
            "ext",
        ),
        ("callbacks.py", "signal.halt", "external_import_call", "ext"),
    ] {
        assert_eq!(
            persisted_reason(&db, path, expression),
            reason,
            "{path} {expression}"
        );
        if !provider.is_empty() {
            assert_eq!(
                persisted_coverage(&db, path, expression),
                [("external".to_owned(), provider.to_owned())],
                "{path} {expression}"
            );
        }
    }
}
