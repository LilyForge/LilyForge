\version "2.24.0"
% An \override of a property no grob has. LilyPond warns and carries on, which makes
% this the raw material for the analysis's "did you mean" diagnostic and a fixture for
% the CompilesWithWarnings expectation.
{ \override NoteHead.nosuchproperty = #4 c4 d }
