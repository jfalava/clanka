"""Extractor for the "companion-schema" projection: one companion's database.

It applies the migrations `MIGRATIONS` in crates/core/src/db.rs lists, in that
order, to an empty in-memory SQLite database and reads the schema SQLite built:
tables, columns, keys, CHECKs, indexes and triggers. Each table and column
records the migration that added it. `memory_vectors`, the sqlite-vec table
crates/core/src/companion.rs creates on open, is read from its SQL there and
marked inferred, since plain SQLite has no vec0 module to create it.
"""

import re
import sqlite3
import sys

from projections import request, result

DB = "crates/core/src/db.rs"
VECTORS = "crates/core/src/companion.rs"

if not request.subject_exists(DB):
    result(entities={})
    sys.exit(0)


def read(path):
    with open(f"{request.root}/{path}", encoding="utf-8") as f:
        return f.read()


block = re.search(r"const MIGRATIONS[^=]*=\s*&\[(.*?)\];", read(DB), re.DOTALL)
if not block:
    sys.exit(f"{DB}: no MIGRATIONS list")
migrations = re.findall(r'include_str!\("(migrations/[^"]+\.sql)"\)', block.group(1))
if not migrations:
    sys.exit(f"{DB}: MIGRATIONS includes no migration")


def top_level_parts(body):
    """Splits a CREATE TABLE body at the commas outside parentheses and quotes."""
    parts, depth, quote, start = [], 0, None, 0
    for i, ch in enumerate(body):
        if quote:
            if ch == quote:
                quote = None
        elif ch in "'\"":
            quote = ch
        elif ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(body[start:i])
            start = i + 1
    parts.append(body[start:])
    return [" ".join(p.split()) for p in parts if p.strip()]


def checks(text):
    """Every CHECK (...) expression in a column or table definition."""
    found = []
    for m in re.finditer(r"\bCHECK\s*\(", text, re.IGNORECASE):
        depth, i = 1, m.end()
        while depth and i < len(text):
            depth += {"(": 1, ")": -1}.get(text[i], 0)
            i += 1
        found.append(text[m.end() : i - 1].strip())
    return found


def strip_comments(sql):
    return re.sub(r"--[^\n]*", "", sql)


conn = sqlite3.connect(":memory:")
born_table, born_column, born_other = {}, {}, {}


def snapshot():
    rows = conn.execute("SELECT type, name, tbl_name FROM sqlite_schema").fetchall()
    cols = {}
    for kind, name, _ in rows:
        if kind == "table":
            cols[name] = [c[1] for c in conn.execute(f'PRAGMA table_xinfo("{name}")')]
    return rows, cols


for path in migrations:
    source = f"crates/core/src/{path}"
    conn.executescript(read(source))
    rows, cols = snapshot()
    for kind, name, _ in rows:
        if kind == "table":
            born_table.setdefault(name, source)
            for col in cols[name]:
                born_column.setdefault((name, col), source)
        else:
            born_other.setdefault(name, source)

tables = conn.execute(
    "SELECT name, sql FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
).fetchall()
virtual = {n for n, sql in tables if sql.upper().startswith("CREATE VIRTUAL TABLE")}
# FTS5 keeps its index in shadow tables named after the virtual table.
shadow = {n for n, _ in tables for v in virtual if n.startswith(f"{v}_")}

entities, relationships = {}, []


def table_entity(name, data, source, inferred=False):
    entity = {
        "kind": "table",
        "label": name,
        "data": data,
        "evidence": [{"kind": "migration", "source": source}],
    }
    if inferred:
        entity["confidence"] = "inferred"
    entities[f"table:{name}"] = entity


def column(table, name, data, source):
    entities[f"column:{table}.{name}"] = {
        "kind": "column",
        "label": name,
        "data": data,
        "evidence": [{"kind": "migration", "source": source}],
    }
    relationships.append(
        {
            "id": f"contains:{table}.{name}",
            "kind": "contains",
            "from": f"table:{table}",
            "to": f"column:{table}.{name}",
        }
    )


def constraint(table, key, kind, label, data, columns=()):
    entities[key] = {"kind": kind, "label": label, "data": data}
    relationships.append(
        {
            "id": f"constraint:{key}",
            "kind": "constraint",
            "from": f"table:{table}",
            "to": key,
        }
    )
    for col in columns:
        relationships.append(
            {
                "id": f"key-column:{key}.{col}",
                "kind": "key-column",
                "from": key,
                "to": f"column:{table}.{col}",
            }
        )


for name, sql in tables:
    if name in shadow:
        continue
    data = {"addedIn": born_table[name].rsplit("/", 1)[-1]}
    if name in virtual:
        data["module"] = re.search(r"USING\s+(\w+)", sql, re.IGNORECASE).group(1)
    else:
        options = sql[sql.rindex(")") + 1 :].upper()
        data["strict"] = "STRICT" in options
        data["withoutRowid"] = "WITHOUT ROWID" in options
    table_entity(name, data, born_table[name])

    body = strip_comments(sql)
    body = body[body.index("(") + 1 : body.rindex(")")]
    parts = top_level_parts(body)
    column_checks, table_checks = {}, []
    for part in parts:
        word = part.split()[0].strip('"').upper()
        if word in ("CHECK", "PRIMARY", "UNIQUE", "FOREIGN", "CONSTRAINT"):
            table_checks += checks(part)
        else:
            column_checks[part.split()[0].strip('"')] = checks(part)
    # ALTER TABLE ... ADD COLUMN appends its definition to the stored SQL too,
    # so added columns' CHECKs are in `parts` as well.

    info = conn.execute(f'PRAGMA table_xinfo("{name}")').fetchall()
    pk = [c[1] for c in sorted(info, key=lambda c: c[5]) if c[5]]
    for _, col, ctype, notnull, default, pk_order, hidden in info:
        if hidden == 1:
            continue
        cdata = {
            "type": ctype or data.get("module", "ANY"),
            "nullable": not notnull and not (pk_order and len(pk) == 1),
            "primaryKey": bool(pk_order) and len(pk) == 1,
            "addedIn": born_column[(name, col)].rsplit("/", 1)[-1],
        }
        if default is not None:
            cdata["default"] = default
        if column_checks.get(col):
            cdata["check"] = " AND ".join(column_checks[col])
        column(name, col, cdata, born_column[(name, col)])

    if len(pk) > 1:
        constraint(
            name, f"key:{name}.pk", "primary-key", f"{name}_pk", {"columns": pk}, pk
        )
    for expr in table_checks:
        key = f"check:{name}({expr})"
        constraint(name, key, "constraint", expr, {"type": "check", "expression": expr})

    fks = {}
    for row in conn.execute(f'PRAGMA foreign_key_list("{name}")'):
        fk_id, _, ref, frm, to, _, on_delete, _ = row
        fk = fks.setdefault(
            fk_id, {"ref": ref, "cols": [], "refs": [], "onDelete": on_delete}
        )
        fk["cols"].append(frm)
        fk["refs"].append(to or "id")
    for fk in fks.values():
        rel = {
            "id": f"relation:{name}({','.join(fk['cols'])})->{fk['ref']}",
            "kind": "relation",
            "from": f"table:{name}",
            "to": f"table:{fk['ref']}",
            "data": {"columns": fk["cols"], "principalColumns": fk["refs"]},
        }
        if fk["onDelete"] != "NO ACTION":
            rel["data"]["onDelete"] = fk["onDelete"]
        relationships.append(rel)

    for _, index, unique, origin, partial in conn.execute(
        f'PRAGMA index_list("{name}")'
    ):
        if origin == "pk":
            continue
        cols = [c[2] for c in conn.execute(f'PRAGMA index_info("{index}")')]
        idata = {"columns": cols, "unique": bool(unique)}
        if partial:
            sql_i = conn.execute(
                "SELECT sql FROM sqlite_schema WHERE name = ?", (index,)
            ).fetchone()[0]
            idata["where"] = " ".join(
                sql_i[re.search(r"\bWHERE\b", sql_i, re.IGNORECASE).end() :].split()
            )
        # SQLite names UNIQUE constraints' indexes by position; name them by their columns.
        key = f"index:{name}({','.join(cols)})" if origin == "u" else f"index:{index}"
        label = f"unique ({', '.join(cols)})" if origin == "u" else index
        entities[key] = {"kind": "index", "label": label, "data": idata}
        relationships.append(
            {"id": f"index:{key}", "kind": "index", "from": f"table:{name}", "to": key}
        )
        for col in cols:
            relationships.append(
                {
                    "id": f"index-column:{key}.{col}",
                    "kind": "index-column",
                    "from": key,
                    "to": f"column:{name}.{col}",
                }
            )

for name, table, sql in conn.execute(
    "SELECT name, tbl_name, sql FROM sqlite_schema WHERE type = 'trigger' ORDER BY name"
):
    head = " ".join(sql[: re.search(r"\bBEGIN\b", sql, re.IGNORECASE).start()].split())
    when = re.search(r"\bWHEN\b(.*)$", head, re.IGNORECASE)
    event = re.search(r"\b(BEFORE|AFTER|INSTEAD OF)\b(.*?)\bON\b", head, re.IGNORECASE)
    raise_ = re.search(r"RAISE\s*\(\s*ABORT\s*,\s*'([^']*)'", sql, re.IGNORECASE)
    data = {
        "type": "trigger",
        "event": " ".join(event.group(0)[:-2].split()) if event else "",
    }
    if when:
        data["when"] = when.group(1).strip()
    if raise_:
        data["aborts"] = raise_.group(1)
    key = f"trigger:{name}"
    constraint(table, key, "trigger", name, data)
    entities[key]["evidence"] = [{"kind": "migration", "source": born_other[name]}]

vectors = re.search(
    r"CREATE VIRTUAL TABLE IF NOT EXISTS (\w+) USING (\w+)\((.*?)\)\"",
    read(VECTORS),
    re.DOTALL,
)
if vectors:
    vname, module, cols = vectors.groups()
    table_entity(vname, {"module": module, "createdOn": "open"}, VECTORS, inferred=True)
    for part in top_level_parts(cols.replace("\\", " ")):
        col, ctype = part.split()[:2]
        cdata = {
            "type": ctype.split("[")[0] if "{" in ctype else ctype,
            "nullable": False,
            "primaryKey": "PRIMARY KEY" in part.upper(),
        }
        if "[" in ctype:
            cdata["databaseType"] = ctype.replace("{dimensions}", "N")
        column(vname, col, cdata, VECTORS)
    relationships.append(
        {
            "id": f"relation:{vname}(memory_id)->memories",
            "kind": "relation",
            "from": f"table:{vname}",
            "to": "table:memories",
            "data": {
                "columns": ["memory_id"],
                "principalColumns": ["id"],
                "enforced": False,
            },
        }
    )

result(schema="database/v0", entities=entities, relationships=relationships)
