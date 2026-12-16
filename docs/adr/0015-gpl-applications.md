# ADR-0015: The applications are GPL-3.0-or-later

**Status**: Accepted

## Context

ADR-0010 licensed the whole workspace `MIT OR Apache-2.0`, apart from the code that runs inside
LilyPond. That serves the libraries, whose purpose is reuse by third-party software. It serves the
applications less well: a permissive licence lets anyone ship a closed derivative of the finished
program. LilyForge is free software, and its users should keep that freedom in every copy they get.

## Decision

`apps/**`, the desktop application, the command-line tool and the language server, are
`GPL-3.0-or-later`. The crates
under `crates/**` stay `MIT OR Apache-2.0`, except for the two directories ADR-0010 already places
under the GPL.

## Consequences

- Anyone may build, modify and redistribute the applications, provided the corresponding source
  stays available under the same licence.
- The libraries remain reusable in software under any licence.
- `deny.toml` admits the GPL for the three application crates by name, and still refuses a copyleft
  dependency.
- The GPL does not cover the LilyForge name, so a redistributed modified version takes another one.
