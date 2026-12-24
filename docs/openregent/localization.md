# External text, fonts and Chinese wrapping

OpenRegent can read its displayed text and a replacement font from outside the
game install. This is an optional departure from the original data: without a
`[localization]` section, the built-in tables and Inknut Antiqua are used as
before.

## Configuration

The section is in the user's `config.toml`:

```toml
[localization]
language = "zh_CN"
directory = "D:/openregent/locales/zh_CN"
font = "D:/openregent/fonts/NotoSansSC-Regular.ttf"
```

- `language` is the locale id, as `zh_CN`.
- `directory` is the directory of UTF-8 translation tables. It may be relative
  to the config file, absolute, or start with `~/`. Omitted, it is
  `locales/<language>` beside the config file.
- `font` is an optional TTF/OTF file. It is relative to the config file,
  absolute, or starts with `~/`.
- An absent section or an empty `language` disables the external text. A
  selected directory or font that will not read is an error, not silently
  ignored.

The choice is read once at startup. Changes apply after starting OpenRegent
again.

## Text files

The directory has one folder per archive, named as the game's file:
`textdata.cam/`, `gpltext.cam/`, `mx_textdata.cam/`, `mx_gpltext.cam/` and
`mx_rgstext.cam/`. Text tables embedded only in the `Data/UIData_*.dat` archive
go in `UIData_1920_1200.dat/`. OpenRegent's own display strings go in
`openregent.cam/ui.toml`, and quest briefing translations in
`openregent.cam/quests.toml`.

Each other `.toml` file is one `STRT` table, its stem the table's four
characters: `GMTX.toml`, `QUES.toml`, `UNTN.toml`. The top-level keys are the
game's indices or keys, and the values are the replacement strings. Folders
are read in game archive order: base archives first, then the expansion's
`mx_` archives, each in name order. Within a table, a later value replaces an
earlier one. A file's parent folder only groups it for proofreading; the
lookup covers the same table name from any archive.

```toml
# textdata.cam/GMTX.toml — numeric indices
5 = " (%d of %d hp, %d 金币)"
10 = "已征募：%s"
23 = "去掉该旗帜吗？\n(你不能收回你的金币)"

# mx_gpltext.cam/QUES.toml — four-character keys
QU06 = "清算之日"
```

- A key of decimal digits is an index, as used by `GMTX`, `AITX`, `QITM` and the
  name tables.
- A four-character ASCII key is a keyed entry, as used by `QUES`, `HPTX`, `UNTN`
  and `ACTN`.
- Values are standard TOML strings, UTF-8 encoded. Use `\n`, `\r`, `\t`,
  TOML multiline strings where the text needs them. Write colour markup as
  `|cRRGGBB` (the form the old string editor's PO files use) or the original
  `\u0001RRGGBB`; XML colour tags are also read. `%s` / `%d` conversions are
  kept exactly as they are in the string.
- Other files in the directory (fonts, READMEs, etc.) are ignored.
- A missing entry falls back to the game's own text. A malformed file, a
  non-string value, or a key that is neither decimal nor four ASCII characters
  refuses that locale with an error naming the file.

The external entry is looked up **before** the game's table, for both ordinal
lookups (`at`, `gmtx`, `activity`, `item`) and keyed lookups (`keyed`, `quest`,
`scenario`, `event`, and the rest). A stored `Ref` read through `get` uses the
same ordinal lookup, so the coffer lines and other indexed controls follow the
external text too. The original `STRT` tables and their CP1250 bytes are
untouched. XML text overrides stay behind the external entry and remain the
fallback for tables the external directory does not name.

The directory is read once at startup into a map. Lookups borrow the loaded
string (`Cow::Borrowed`) instead of formatting or allocating; the common case is
one hash lookup for each displayed string.

## Display names and whole interface strings

Not all the original's words come from `STRT`. A unit or spell's displayed name
is the `HEAD` title in its `DUNT`/`DACT` descriptor, and OpenRegent drew these
directly. The external locale's `UNTN` and `ACTN` entries now replace those
names wherever they are shown, without changing the internal `HEAD` name that
scripts and mods use. With no external entry, the descriptor title stays as it
was.

The base `UNTN` table has no entries for expansion units. Their names are in
the translated dialog tables (`MX00`, `MX02`, `MX04`, `MX06`, `MX08`, `MX22`
for the buildable kinds); `mx_textdata.cam/UNTN.toml` supplies those names and
the level naming convention (`2级…`, `3级…`) for the whole expansion building
set without changing the descriptor lookup.

The text tables embedded in `Data/UIData_1920_1200.dat` (`APd9`, `APda`, `APdb`
and `APdc`) are another source the original PO catalog misses. They are read by
the same external table lookup, so their translated TOMLs cover the quest map
and its options.

OpenRegent's own menus and settings have words no `STRT` index can identify.
`openregent.cam/ui.toml` maps each complete English source string to its
translation:

```toml
"Adjust Settings" = "调整设置"
"PROFILE" = "档案"
"BOOK OF LORE" = "知识之书"
```

The menu's font measurement, wrapping and drawing pass consult this map before
handling an entire string. A missing key falls through unchanged. It applies
only to whole strings, so names, values and formatting stay untouched.

The Book of Lore uses the same dictionary for its tabs, headings, stat names
and lock hints. Its generated strings (`{seen} OF {total} DISCOVERED`, the
`Unlock: … kills` line and the seen/slain/destroyed counter) keep placeholders
in the source key and substitute the values after translation. Lore entry
titles also come through `UNTN`; the supplemental table covers expansion
monsters and the named quest variants as well as buildings.

Quest backgrounds and goals are not in the `STRT` tables either: they come
from `<Long>` and `<Short>` of each quest's `.mqxml` definition. The optional
`openregent.cam/quests.toml` overrides them by quest code, before the list,
briefing pages and pause menu receive the quest:

```toml
"QU01.short" = "建造一座竞技场即可赢得本任务。"
"QU01.long" = "不要绝望，陛下。…"
```

`short` is the briefing's goals text (the definition's `<Short>` and the goals
box on the summary page); `long` is its background text. A key without an
override keeps the definition's original text. The source `.mqxml` files are
untouched.

### Converting gettext PO catalogs

[`tools/po_to_locale.py`](../../tools/po_to_locale.py) converts `.po` files into
this directory format:

```sh
python tools/po_to_locale.py <out> <cam-po-dir>...
```

Each source directory is named for its CAM (`textdata.cam`, `mx_textdata.cam`)
and its `<table>.po` becomes `<out>/<cam>/<table>.toml`. A PO `msgctxt` that is
a decimal `u32` holding four printable ASCII bytes, as old export tools wrote
for keyed tables, becomes that four-character key (`QU06`); a numeric index
stays decimal. Untranslated entries are left out so the game's own text remains
the fallback; an explicitly empty `msgstr` is kept.

## Font

When `font` is set, its first proportional face precedes the two built-in Inknut
Latin subsets, which still stand behind it for glyphs the chosen font lacks;
egui's fonts remain the final fallback. The font file is read once and inserted
into egui's font definitions once.

The configured face's size, line share, capital height, ascent and digit height
are measured from its loaded glyphs, instead of using Inknut's constants. This
keeps the existing half-point sizing and vertical placement calibrated for the
chosen face.

## Chinese wrapping

Chinese has no spaces between words. The shared wrapper therefore treats each
CJK character — Han, kana, Hangul and Chinese/fullwidth punctuation — as its own
word, so a line may break between any two. A contiguous run of non-CJK
characters remains a word, as it was for Latin text. Explicit spaces and
indentation are preserved; a too-long word still stands alone.

The game's message box uses the same rule when it decides that the next word
would not fit its row. Its per-character advance for a non-ASCII character is
measured from the loaded font rather than approximated by the widest ASCII
glyph. This is display code only: the simulation, saves and network protocol do
not change.

The shared `wrap` function, the message box's tests and the real font-backed
layout remain the guards for this behaviour. There is no language-specific
dictionary segmentation or Chinese grammar in the text layer.
