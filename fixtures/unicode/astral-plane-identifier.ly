\version "2.24.0"
% U+1D11E MUSICAL SYMBOL G CLEF used as the *first character of an identifier*, not inside a
% string or markup (contrast `unicode/astral-plane.ly`). Category `So` (Symbol, other) — not a
% Unicode letter — yet real LilyPond accepts it as an identifier character regardless, which is
% the finding that corrected `docs/LILYPOND-GRAMMAR.md` §4.1 away from grounding "letter" in
% Unicode's `Alphabetic` property. Verified: `lilyparse`'s lexer must classify any non-ASCII
% character as word-forming, not only alphabetic ones.
𝄞melody = { c4 d4 e4 f4 }
{ \𝄞melody }
