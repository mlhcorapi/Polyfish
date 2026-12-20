# V1 starting boards

These are unplayed saved states from the public generator at
[98a7e8db](https://github.com/HenBOMB/Polyfish/tree/98a7e8db/polyfish-rs).
They keep the same replay commands and strategic situations meaningful
after the seed change. Each line inside `tiles` is one board row.

To regenerate, serialize `generate(MapGenSettings { ... })` at that revision
with Drylands, Legacy, version 115, and the settings below. The strategy
cases use symmetric maps. The replay cases use asymmetric maps.

| Case | Size | Seed | Tribes |
| --- | --- | --- | --- |
| rewind | Small | 0 | Imperius, Bardur |
| harvest | Small | 1 | Imperius, Bardur |
| quadrant | Normal | 9 | Imperius, Bardur |
| partial | Small | 3 | XinXi, Imperius |
| archery | Tiny | 1410088 | Imperius, Bardur |
| smithery | Tiny | 1617244 | Bardur, Oumaji |
| chivalry | Tiny | 1616042 | Hoodrick, Yadakk |

The chivalry and smithery boards were regenerated in the fork (mlhcorapi/Polyfish, rules v123, Polytopia-Bot plan 11)
from this fork's generator with the same settings, because under the v123 rules the Strategist wins the old boards
before it researches the technology. Each seed is the first from the old one on where the Strategist researches the
technology and, in the same turn, trains the unit (and, for Smithery, builds a Forge):

- chivalry: old seed 1616004 (won at turn 15). Fork PR 1 (vision and technology rules) chose 1616168; fork PR 2 (city,
  income and connection rules) won that board at turn 19 and chose 1616042.
- smithery: old seed 1617137, won at turn 17 under fork PR 2's rules; 1617244.
