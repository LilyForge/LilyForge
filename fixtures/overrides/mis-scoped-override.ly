\version "2.24.0"
% StaffSymbol is created at Staff level, not Voice: this override is issued one level too deep to
% affect it, the commonest real-world override mistake (docs/GLOSSARY.md's `\override` entry).
% Compiles cleanly regardless (LilyPond does not diagnose this); the semantic model's OverrideSite is
% what makes the mismatch representable at all, for the analysis to turn into a diagnostic.
\new Staff {
  \new Voice {
    \override StaffSymbol.color = #red
    c4 d4
  }
}
