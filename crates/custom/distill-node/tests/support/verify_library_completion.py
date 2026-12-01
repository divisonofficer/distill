#!/usr/bin/env python3
"""Focused offline verification using existing default-target artifacts; never invokes Cargo.

This checkout must already have node and shell dependency rlibs. Missing cached artifacts
are an explicit blocker, not a reason to build a second target directory or change profiles.
"""
import glob
import json
import os
from pathlib import Path
import subprocess

os.chdir(Path(__file__).resolve().parents[5])
DEPS = Path("target/debug/deps")


def newest(crate):
    return max(DEPS.glob("lib" + crate + "-*.rlib"), key=lambda p: p.stat().st_mtime)


def fingerprints(crate, package):
    suffix = newest(crate).stem.rsplit("-", 1)[1]
    path = Path("target/debug/.fingerprint") / (package + "-" + suffix) / ("lib-" + crate + ".json")
    return {d[1]: d[3] for d in json.loads(path.read_text())["deps"]}


def resolve(crate, wanted):
    matches = []
    for filename in glob.glob("target/debug/.fingerprint/*/lib-" + crate):
        path = Path(filename)
        fingerprint = int.from_bytes(bytes.fromhex(path.read_text().strip()), "little")
        suffix = path.parent.name.rsplit("-", 1)[1]
        lib = DEPS / ("lib" + crate + "-" + suffix + ".rlib")
        if lib.exists() and fingerprint == wanted:
            matches.append(lib)
    if len(matches) != 1:
        raise RuntimeError("Missing/unverifiable cached artifact: " + crate)
    return matches[0]


def compile_and_run(source, output, crates, abort=False, test=False):
    command = ["rustc", "--edition=2024"]
    if abort:
        command += ["-C", "panic=abort"]  # Match the already-built shell artifact, no rebuild.
    if test:
        command += ["--test"]
    command += [source, "-L", "dependency=" + str(DEPS), "-o", output]
    for name, path in crates.items():
        command += ["--extern", name + "=" + str(path)]
    print(" ".join(command), flush=True)
    subprocess.run(command, check=True)
    subprocess.run([output], check=True, timeout=45)


node = fingerprints("distill_node", "distill-node")
# Type-check current real node wiring without codegen, relinking or a Cargo build.
metadata = ["rustc", "--edition=2024", "--crate-name", "distill_node", "--crate-type", "lib", "--emit=metadata", "crates/custom/distill-node/src/lib.rs", "-L", "dependency=" + str(DEPS), "-o", "target/debug/library_live_node_check.rmeta"]
for name, wanted in node.items():
    metadata += ["--extern", name + "=" + str(resolve(name, wanted))]
print("metadata-only node check with cached artifacts", flush=True)
subprocess.run(metadata, check=True, env=dict(os.environ, CARGO_PKG_VERSION="0.1.0"))
node_crates = {name: resolve(name, node[name]) for name in ["serde", "serde_json", "ring", "url", "thiserror", "libc", "tokio"]}
node_crates["tempfile"] = newest("tempfile")
for name in ["library_chat_adapter", "library_chat_bridge"]:
    compile_and_run("crates/custom/distill-node/tests/" + name + ".rs", "target/debug/" + name + "_unit", node_crates, test=True)

shell = fingerprints("distill_shell", "distill-shell")
needed = ["serde", "serde_json", "url", "thiserror", "libc", "tempfile", "tokio", "distill_sampler", "distill_sampling_types", "futures", "regex", "reqwest", "distill_extra_ca", "agent_client_protocol"]
shell_crates = {name: resolve(name, shell[name]) for name in needed}
shell_crates["ring"] = node_crates["ring"]  # Store-internal digest/OS RNG types never cross crates.
compile_and_run("crates/custom/distill-node/tests/support/library_completion_fixture.rs", "target/debug/library_completion_fixture", shell_crates, abort=True)
