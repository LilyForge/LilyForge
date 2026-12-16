\version "2.24.0"
% A grace note at the very start of a piece, before the first main note: its measurePosition
% carries a negative grace component that reaches exactly zero at the main note. This is the
% construction the semantic model's Moment/Duration oracle probe uses against a real installation
% (docs/GLOSSARY.md's `moment` entry).
{ \grace { d16 } c4 }
