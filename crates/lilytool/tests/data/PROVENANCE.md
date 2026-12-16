# Captured LilyPond output

Test data for `crates/lilytool/tests/capability.rs`. **Every file here was captured from a real
LilyPond installation**, by running the command recorded below and redirecting its standard output
to the file. None of it was hand-written, and none of it may be: the whole point of these files is
that they are what LilyPond actually prints, so a hand-edited one would assert that this crate
parses a shape LilyPond does not produce.

Captured on **2026-07-28**, on macOS 14.8.7 (Darwin 23.6.0), Apple Silicon.

| File | Command | Installation |
|---|---|---|
| `dhelp-2.24.4.txt` | `LC_ALL=C lilypond -dhelp` | GNU LilyPond 2.24.4, official generic macOS build |
| `dhelp-2.26.0.txt` | `LC_ALL=C lilypond -dhelp` | GNU LilyPond 2.26.0, Homebrew |
| `help-2.24.4.txt` | `LC_ALL=C lilypond --help` | as above |
| `help-2.26.0.txt` | `LC_ALL=C lilypond --help` | as above |
| `help-2.26.0-it_IT.txt` | `LC_ALL=it_IT.UTF-8 LANG=it_IT.UTF-8 lilypond --help` | as above |
| `version-2.24.4.txt` | `LC_ALL=C lilypond --version` | as above |
| `version-2.26.0.txt` | `LC_ALL=C lilypond --version` | as above |
| `version-2.26.0-it_IT.txt` | `LC_ALL=it_IT.UTF-8 LANG=it_IT.UTF-8 lilypond --version` | as above |

## The one substitution

`dhelp-2.24.4.txt` line 20 — the `datadir` option's default — read

```text
  datadir ("/opt/lilypond-2.24.4/share/lilypond/2.24.4")
```

and now reads

```text
  datadir ("/opt/lilypond-2.24.4/share/lilypond/2.24.4")
```

because that installation lives under a home directory and `docs/NON-GOALS.md` §8 says a home
directory does not go into a file we publish. It is the only edit made to any file here, it changes
one path to another path of the same shape, and no test asserts on its value.

## Why two versions

`lilytool` requires captured output from at least two LilyPond
releases, and requires that feeding both to `lilytool::Capabilities` produce **different** results
with no version comparison anywhere in the parsing code path. The two chosen differ in ways that
make that check meaningful rather than nominal:

| | 2.24.4 | 2.26.0 |
|---|---|---|
| Options listed | 51 | 54 |
| Backends | `ps`, `svg` | `ps`, `cairo`, `svg` |
| Only in 2.24 | `svg-woff` | — |
| Only in 2.26 | — | `first`, `last`, `read-file-list`, `staff-size` |
| Guile | 2.2 | 3.0 |

The `backend` option's description is also spelled differently — `'ps and 'svg` against
`'ps', 'cairo', and 'svg'` — which is why the backend scan reads Scheme symbol literals rather than
matching a sentence.

## The Italian captures

`--version` and `--help` **are** localised; `-dhelp` is **not**, on either release. So the Italian
files exist to prove two specific things, and there is no Italian `-dhelp` because there would be
nothing for it to prove:

- `version-2.26.0-it_IT.txt` says `GNU LilyPond 2.26.0 (in esecuzione Guile 3.0)`, and the version
  and Guile parsers must read it identically to the English form. This is a real regression risk on
  a developer machine with an Italian locale, which is where this project is written.
- `help-2.26.0-it_IT.txt` has translated descriptions and untranslated option spellings, which is
  why the format scan reads `--pdf` and never the words beside it.
