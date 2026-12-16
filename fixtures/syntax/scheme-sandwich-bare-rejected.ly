\version "2.24.0"
% The negative half of finding 3 (`docs/LILYPOND-GRAMMAR.md` §3): `#{ … #}` is LilyPond's own
% escape back from Scheme into LilyPond syntax, but it is recognised only when the lexer is
% already mid-datum inside an open `#( … )`/`$( … )` read — never at a bare assignment RHS. Here
% `#{` is reached directly after `=`, with no enclosing Scheme read open yet, so Guile's own
% reader intercepts it as its unrelated `#{ symbol }#` extended-symbol syntax before LilyPond's
% lexer gets a turn, and the whole thing fails with an "Unbound variable" error rather than being
% accepted as the sandwich. Contrast `fixtures/scheme/lily-in-scheme-one-level.ly`, where the same
% `#{ … #}` text compiles because it sits inside an already-open `#( … )`.
melody = #{ c4 d4 e4 f4 #}
{ \melody }
