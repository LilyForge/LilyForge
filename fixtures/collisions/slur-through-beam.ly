\version "2.24.0"
% A slur forced through a beam it would normally avoid.
{ \override Slur.positions = #(quote (-1 . -1)) c8( d e f) }
