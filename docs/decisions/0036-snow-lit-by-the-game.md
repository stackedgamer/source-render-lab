# 0036 Settled snow lit by the game's own picture
**Status:** replaced by 0037   **Date:** 2026-12-04
**Context:** Snow drawn over the game's picture (`weather.md`) must take the game's light (shadows, shading of bumps, dark corners) or it glows flat white. The light a surface gets is its brightness over its plain colour, and the layer sees only the lit picture.
**Decision:** The light is guessed from the picture's brightness around the point (8x8 pixels) over a mid grey (0.3), by brightness alone, no less than 0.8 of the scene's average brightness, at most white. Tested first outside the app: without the plain colour the snow still read as snow, a little greyer, the ground's pattern faintly through. The floor keeps dark materials (duster's black platform) from taking near-black snow.
**Rejected:** A plain-colour pass (a second game frame with `mat_fullbright 1`, or the path tracer): cleaner, whiter snow at twice the game's drawing. A ratio per channel: tinted the snow purple and yellow where the plain colour's hue differed from the game's.
**Revisit if:** snow on dark maps or dark materials looks wrong in use, or a plain colour comes cheaply (the tracer's per-map bake, slice 6).
