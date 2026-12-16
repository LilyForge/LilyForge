\version "2.24.0"
% \language changes mid-file: note words before the directive resolve against the default
% (nederlands) table, note words after it resolve against italiano's — the semantic model's
% LanguageTimeline must track this correctly, both before and after the directive.
melodyBefore = { c4 d4 e4 f4 }
\language "italiano"
melodyAfter = { do4 re4 mi4 fa4 }
{ \melodyBefore \melodyAfter }
