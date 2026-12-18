---
layout: default
title: "Prone firing offset"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Prone firing offset

Kratos PP v0.2.4 changes the muzzle of infantry whose final rules leave `Fearless=no`.
Use these three keys in the ART section named by the infantry type's final `Image=`.
Each can enable Auto.

```ini
[GI]
PrimaryCrawlingFLH=20,0,20
ElitePrimaryCrawlingFLH=30,0,20
SecondaryCrawlingFLH=0,0,20
```

The three numbers are forward, lateral and vertical offsets in leptons. While standing,
the infantry uses its named primary or secondary fire coordinate. While prone, an
omitted coordinate defaults to the matching standing offset with height 20. Elite rank
selects the elite offsets even when the unit still uses its ordinary gun.

For the elite secondary weapon, v0.2.4 reads `EliteSecondaryFireFLH` for both stances.
Giving that key an explicit height also sets the prone height. If omitted, the prone
offset uses `SecondaryFireFLH` with height 20. The similarly named
`EliteSecondaryCrawlingFLH` has no effect in this release. Only weapon slots 0 and 1
use these rules. [Upstream ART reader](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLHData.h#L19-L39)

VERA resolves the offset for each shooter when calculating its projectile, muzzle
animation and positioned report sound. Infantry sharing a type can stand and crawl
independently. [Upstream stance and rank selection](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/CrawlingFLH.cpp#L17-L90)
