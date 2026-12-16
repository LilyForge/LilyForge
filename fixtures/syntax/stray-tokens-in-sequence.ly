\version "2.24.0"
% Three illegal `@` characters spliced into an otherwise valid note sequence. Real LilyPond
% recovers within the sequence: one "Ignoring non-music expression" warning per stray token,
% and `e4 f4` still sound. This is the parser's model for token-level recovery — see
% docs/LILYPOND-GRAMMAR.md.
{ c4 d4 @@@ e4 f4 }
