"""Extractor for the "app-parity" projection: which CLI commands the app runs.

The test `every_command_is_in_the_app_or_says_why_not` in crates/cli/src/main.rs
holds every `clanka` command to one of three lists: IN_THE_APP (with the
`clanka rpc` method the app calls for it), LATER (with the app release that
brings it) and CLI_ONLY. This reads those lists and the methods `methods!`
declares in crates/protocol/src/lib.rs, with the PROTOCOL they are versioned by.
"""

import re
import sys

from projections import request, result

PROTOCOL = "crates/protocol/src/lib.rs"
MAIN = "crates/cli/src/main.rs"

if not request.subject_exists(PROTOCOL):
    result(entities={})
    sys.exit(0)


def read(path):
    with open(f"{request.root}/{path}", encoding="utf-8") as f:
        return f.read()


def strip_comments(text):
    return re.sub(r"//[^\n]*", "", text)


protocol = read(PROTOCOL)
main = strip_comments(read(MAIN))

version = re.search(r"pub const PROTOCOL: u32 = (\d+);", protocol)
block = re.search(r"methods!\s*\{(.*?)\n\}", protocol, re.DOTALL)
if not version or not block:
    sys.exit(f"{PROTOCOL}: no PROTOCOL or methods! block")
methods = re.findall(
    r'(\w+)\s*=\s*"([^"]+)"\s*\(([^)]*)\)\s*->\s*([^;]+);',
    strip_comments(block.group(1)),
)
if not methods:
    sys.exit(f"{PROTOCOL}: methods! declares no method")


def const_list(name):
    m = re.search(rf"const {name}: &\[[^\]]*\] = &\[(.*?)\];", main, re.DOTALL)
    if not m:
        sys.exit(f"{MAIN}: no {name} list")
    return m.group(1)


in_the_app = re.findall(
    r'\(\s*"([^"]+)"\s*,\s*"([^"]+)"\s*\)', const_list("IN_THE_APP")
)
later = re.findall(r'\(\s*"([^"]+)"\s*,\s*(\d+)\s*\)', const_list("LATER"))
cli_only = re.findall(r'"([^"]+)"', const_list("CLI_ONLY"))

LANES = {
    "app": "In the app",
    "later": "Coming to the app",
    "terminal": "Terminal only",
}
AREAS = {
    "": "Companions",
    "doctor": "doctor.*",
    "soul": "soul.*",
    "lore": "lore.*",
    "embedding": "embedding.*",
    "export": "export.*",
    "hermes": "hermes.*",
}

entities, relationships = {}, []


def boundary(key, label, icon):
    entities[key] = {"kind": "module", "label": label, "data": {"icon": icon}}


def contain(parent, child):
    relationships.append(
        {"id": f"contains:{child}", "kind": "contains", "from": parent, "to": child}
    )


for lane, label in LANES.items():
    boundary(
        f"lane:{lane}",
        label,
        {"app": "app-window", "later": "rocket", "terminal": "square-terminal"}[lane],
    )

# The label carries the version, so a PROTOCOL bump shows as this boundary modified.
boundary("protocol", f"clanka rpc, PROTOCOL {version.group(1)}", "cable")
entities["protocol"]["evidence"] = [{"kind": "file", "source": PROTOCOL}]

for _, wire, params, answer in methods:
    area = wire.split(".")[0] if "." in wire else ""
    if area not in AREAS:
        AREAS[area] = f"{area}.*"
    key = f"area:{area or 'companions'}"
    if key not in entities:
        boundary(key, AREAS[area], "braces")
        contain("protocol", key)
    entities[f"method:{wire}"] = {
        "kind": "method",
        "label": wire,
        "data": {
            "icon": "braces",
            "detail": f"{params.strip()} → {' '.join(answer.split())}",
        },
        "evidence": [{"kind": "file", "source": PROTOCOL}],
    }
    contain(key, f"method:{wire}")


def command(name, lane, detail=None):
    key = f"command:{name}"
    entities[key] = {
        "kind": "command",
        "label": f"clanka {name}",
        "data": {"icon": "terminal", "home": LANES[lane]},
        "evidence": [{"kind": "file", "source": MAIN}],
    }
    if detail:
        entities[key]["data"]["detail"] = detail
    contain(f"lane:{lane}", key)


for name, wire in in_the_app:
    command(name, "app")
    relationships.append(
        {
            "id": f"runs:{name}",
            "kind": "runs",
            "from": f"command:{name}",
            "to": f"method:{wire}",
        }
    )
for name, release in later:
    command(name, "later", f"app release {release}")
for name in cli_only:
    command(name, "terminal")

result(entities=entities, relationships=relationships)
