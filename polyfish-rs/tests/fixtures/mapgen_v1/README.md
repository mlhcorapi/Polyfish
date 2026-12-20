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
| smithery | Tiny | 1617137 | Bardur, Oumaji |
| chivalry | Tiny | 1616168 | Hoodrick, Yadakk |

The chivalry board was regenerated in the fork (mlhcorapi/Polyfish, rules v123, Polytopia-Bot plan 11) from this
fork's generator with the same settings and seed 1616168. Under the v123 rules the Strategist won the old board
(seed 1616004) at turn 15, before it researched Chivalry; 1616168 is the first seed from 1616004 on where it researches
Chivalry and trains a Knight in the same turn.
