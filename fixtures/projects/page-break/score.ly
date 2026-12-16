\version "2.26.0"

% A page break forced mid-piece: two pages from one score, so
% SourceMap::at can be exercised against a genuine one-to-many case — the same
% source Span rendered on two different SVG pages.
{
  c4 d e f
  \pageBreak
  g4 a b c'
}
