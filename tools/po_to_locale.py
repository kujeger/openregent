#!/usr/bin/env python3
"""Turn gettext PO catalogs into OpenRegent's external UTF-8 text tables.

    python tools/po_to_locale.py <out> <cam-po-dir> [<cam-po-dir> ...]

Each source directory is named after its CAM (`textdata.cam`, `mx_textdata.cam`).
Its `<table>.po` files become `<out>/<cam>/<table>.toml`. A `msgctxt` is the
table's decimal index or four-character key, often stored as a decimal `u32`;
its `msgstr` is the replacement text. A `msgctxt` whose little-endian bytes
are four printable ASCII characters becomes that key (`QU06`), while a
numeric index stays decimal.
OpenRegent reads base CAM folders before `mx_` folders, so keeping each PO
catalog in its own CAM folder preserves the base/expansion overlay order.

An untranslated entry (`msgstr == msgid`) is left out so the game's own text
is the fallback. An explicitly empty translation is kept: the completed
Chinese GMTX leaves string 6 blank on purpose.

Only the Python standard library is needed.
"""

import ast
import json
import pathlib
import sys


def unquote(line: str) -> str:
    """A PO quoted string, with the escapes gettext writes."""
    if not line.startswith('"'):
        raise ValueError(f"expected a quoted string: {line!r}")
    return ast.literal_eval(line)


def read_po(path: pathlib.Path) -> dict[str, str]:
    """One PO catalog's `msgctxt -> msgstr` map."""
    entries: list[dict[str, str]] = []
    current: dict[str, str] = {}
    field: str | None = None

    for number, line in enumerate(path.read_text(encoding="utf-8-sig").splitlines()):
        text = line.strip()

        if not text:
            if current:
                entries.append(current)
                current = {}
            field = None
            continue

        if text.startswith("#"):
            continue

        for name in ("msgctxt", "msgid", "msgstr"):
            if text == name or text.startswith(f"{name} "):
                value = text[len(name) :].strip()
                current[name] = unquote(value) if value else ""
                field = name
                break
        else:
            if text.startswith('"') and field is not None:
                current[field] += unquote(text)
            elif text.startswith('"'):
                raise ValueError(f"{path}:{number + 1}: string outside an entry")
            else:
                raise ValueError(f"{path}:{number + 1}: unsupported PO field {text!r}")

    if current:
        entries.append(current)

    result: dict[str, str] = {}

    for entry in entries:
        context = entry.get("msgctxt")
        if context is None:
            continue
        if context in result:
            raise ValueError(f"{path}: duplicate msgctxt {context!r}")

        translated = entry.get("msgstr", "")
        source = entry.get("msgid", "")
        if translated != source or not source:
            result[context] = translated

    return result


def key_valid(key: str) -> bool:
    return (key.isascii() and key.isdigit()) or (
        len(key.encode("utf-8")) == 4 and key.isascii()
    )


def external_key(context: str) -> str:
    """The lookup key for a PO context."""
    if context.isascii() and context.isdigit():
        number = int(context)
        if number <= 0xFFFF_FFFF:
            raw = number.to_bytes(4, "little")
            if all(0x20 <= byte <= 0x7E for byte in raw):
                key = raw.decode("ascii")
                if key_valid(key):
                    return key
    return context


def toml_string(text: str) -> str:
    """A TOML basic string (JSON's escapes are a subset of TOML's)."""
    return json.dumps(text, ensure_ascii=False)


def main(argv: list[str]) -> int:
    if len(argv) < 3:
        print(__doc__, file=sys.stderr)
        return 2

    out = pathlib.Path(argv[1])
    sources = [pathlib.Path(arg) for arg in argv[2:]]
    written = values = 0

    for source in sources:
        if not source.is_dir():
            raise ValueError(f"{source}: not a PO directory")
        if not source.name.endswith(".cam"):
            raise ValueError(f"{source}: source directory is not named for a .cam archive")

        cam_out = out / source.name
        cam_out.mkdir(parents=True, exist_ok=True)

        for path in sorted(source.glob("*.po")):
            table = path.stem
            if len(table) != 4 or not table.isascii():
                raise ValueError(f"{path}: table name is not four ASCII characters")

            entries = {}
            for context, text in read_po(path).items():
                key = external_key(context)
                if not key_valid(key):
                    raise ValueError(f"{path}: bad msgctxt {context!r}")
                entries[key] = text

            lines = [
                f"# {table} — UTF-8 text for OpenRegent's external localization.\n",
                "# Generated from gettext PO catalogs; keys are STRT indices or ids.\n",
            ]

            numeric = sorted(
                (int(key), key) for key in entries if key.isascii() and key.isdigit()
            )
            named = sorted(
                key for key in entries if not (key.isascii() and key.isdigit())
            )

            for _, key in numeric:
                lines.append(f"{toml_string(key)} = {toml_string(entries[key])}\n")

            if numeric and named:
                lines.append("\n")

            for key in named:
                lines.append(f"{toml_string(key)} = {toml_string(entries[key])}\n")

            (cam_out / f"{table}.toml").write_text(
                "".join(lines), encoding="utf-8", newline="\n"
            )
            written += 1
            values += len(entries)

    print(f"wrote {written} tables ({values} values) in CAM folders under {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
