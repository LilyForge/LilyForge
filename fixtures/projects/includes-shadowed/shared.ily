\version "2.24.0"

% This file's own presence, right beside `main.ly`, is the point of this fixture: the include
% below must resolve to *this* file, because the including file's own directory is first in
% LilyPond's search order (`docs/PROJECTS.md`) — before the working directory,
% before the data tree, and before any `-I` entry, none of which this fixture even needs to
% provide to make the point.
shadowedMusic = \relative c' { c4 c c c }
