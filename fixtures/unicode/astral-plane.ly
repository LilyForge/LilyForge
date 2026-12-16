\version "2.24.0"
% U+1D11E MUSICAL SYMBOL G CLEF: four UTF-8 bytes, one code point, two UTF-16 code
% units. LilyPond counts diagnostic columns in code
% points, so this is the fixture that catches a byte-offset or a UTF-16 assumption.
{ c4^\markup { "𝄞 astral" } d4 }
