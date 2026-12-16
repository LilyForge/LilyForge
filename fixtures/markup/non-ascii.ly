\version "2.24.0"
% Non-ASCII inside markup: accented Latin, Greek, and a base letter followed by a
% combining acute accent — which is two code points that render as one glyph.
{ c4^\markup { "Andante mélancolique αβγ é (é)" } }
