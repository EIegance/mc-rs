# Beta 1.7.3 terrain generator - reference spec (WG-BETA-0)

Source of truth for slice 8 (WG-BETA-1, `mc-core/src/beta/`) and for PRESETS-2.md section 3.8. Everything here was read from the
decompiled b1.7.3 client jar and is checked by the real generator's goldens (section 11). The decompiled sources live in
`reference/beta173/src/` (git-ignored, never committed); class names below are the Ornithe/feather names used there
(`OverworldChunkGenerator` = b1.7.3 `ChunkProviderGenerate`, `BiomeSource` = `WorldChunkManager`, `CaveWorldCarver` = `MapGenCaves`,
`Generator` = `MapGenBase`, `ChunkCache` = `ChunkProvider`, `Feature` = `WorldGenerator`).

## 1. Reference, mappings, licences

- Jar: Mojang's `b1.7.3` client.jar from `piston-meta.mojang.com` (version manifest -> `b1.7.3.json`, sha1
  `43db9b498cb67058d2e12d394e6507722e71bb45`, 1 465 375 bytes). **Mojang's manifest lists no server jar for b1.7.3**; the client jar
  holds the whole world code (`World`, generator, features, blocks), which is all the harness needs.
- Names: Ornithe `feather` `b1.7.3-client+build.26` (`-mergedv2.jar`: official -> intermediary -> named). Feather is CC0-1.0
  (OrnitheMC/feather-mappings LICENSE). Remapped with the repo's tiny-remapper, decompiled with the repo's Vineflower 1.12.0.
- `python -I tools/oracle_beta/fetch_reference.py` does fetch / map / remap / decompile into `reference/beta173/` (jars in
  `reference/beta173/jars/`, sources in `src/`). It talks to Mojang hosts and `maven.ornithemc.net` only and is idempotent. Done on
  Azure (`~/mc-rs/reference/beta173`) and Oracle; the sources were also copied to the PC's `reference/beta173/src` for reading.
  `.gitignore` covers `/reference/`, `/oracle/golden/`, `/oracle/build/`, `*.jar`, `*.class`.
- Beta generators by third parties (Modern Beta, BlueStaggo, LGPL-3.0 per the preset doc) were **not** consulted.

## 2. Conventions

- Heights 0..127 (128 tall), chunk = 16 x 16, ids are bytes (all ids used exist in 1.6.4). Block array index **`(x * 16 + z) * 128 + y`**
  (`x << 11 | z << 7 | y`), x = local 0..15. Heightmap index **`z << 4 | x`** (z-major), value = y of the first non-opaque block
  above the topmost block with `OPACITIES != 0` (i.e. top solid y + 1). Per-column arrays from the climate (`temperatures`,
  `downfalls`, biomes) are **`x * 16 + z`**. Nibble arrays (metadata, sky, block light) are `(x<<11 | z<<7 | y) / 2`, low nibble first.
- Randoms are `java.util.Random` (48-bit LCG). `setSeed(s)` scrambles `(s ^ 0x5DEECE66D) & (2^48-1)`; `nextInt(bound)`, `nextLong`,
  `nextDouble`, `nextFloat`, power-of-two shortcut as in Java. The repo's `JavaRandom` is the port to use. All noise below uses
  `float`/`double` exactly as the source: **float constants widen to double** (`0.025F` is `0.02500000037252903`), `MathHelper.sin/cos`
  are the 65 536-entry float table `SINE_TABLE[i] = (float)sin(i * PI * 2 / 65536)` indexed `(int)(x * 10430.378F) & 65535`
  (cos adds `16384.0F` before the cast).
- Seed = the world seed `S` (long). Dimension = overworld, sea level constant **64** (water fills y < 64, top water block y 63).

## 3. Noise primitives

**ImprovedNoise(Random r)**: `offsetX = r.nextDouble()*256`, `offsetY`, `offsetZ` (in that order); `perm[0..256) = identity`; for
`i in 0..256: j = r.nextInt(256 - i) + i; swap(perm[i], perm[j]); perm[i+256] = perm[i]` (`perm[i+256]` copies the *new* `perm[i]`).
`noise(x,y,z)`: add the offsets, floor (`(int)` then `-1` if value < int), `& 255`, fractional parts, fade `t^3 (t (6t - 15) + 10)`,
classic Perlin corner hashing `A = perm[X]+Y`, `AA = perm[A]+Z`, `AB = perm[A+1]+Z`, `B = perm[X+1]+Y`, `BA = perm[B]+Z`, `BB = perm[B+1]+Z`,
trilinear `lerp` of `grad(perm[..], ...)`; `grad(h,x,y,z)`: `h &= 15; u = h < 8 ? x : y; v = h < 4 ? y : (h == 12 || h == 14 ? x : z);
return ((h&1)==0 ? u : -u) + ((h&2)==0 ? v : -v)`. `lerp(t,a,b) = a + t*(b-a)`.

**ImprovedNoise.add(values, x,y,z, sizeX,sizeY,sizeZ, scaleX,scaleY,scaleZ, noiseScale)** adds `noise * (1/noiseScale)` to `values` (it
does not overwrite). Two code paths, both must be ported exactly (see `ImprovedNoise.add` in the reference):
- `sizeY == 1` (2-D slice, y ignored): index `values[xi * sizeZ + zi]`; per column: `p = perm[X]`, `pa = perm[p] + Z`, `q = perm[X+1]`,
  `qa = perm[q] + Z`; `a = lerp(fadeX, grad2(perm[pa], fx, fz), grad3(perm[qa], fx-1, 0.0, fz))`, `b = lerp(fadeX, grad3(perm[pa+1], fx,
  0.0, fz-1), grad3(perm[qa+1], fx-1, 0.0, fz-1))`, result `lerp(fadeZ, a, b)`. **Note the mix**: the first corner uses the 3-argument
  `gradientDot(hash, x, z)` (`h&=15; u = (1-((h&8)>>3))*x; v = h<4 ? 0 : (h==12||h==14 ? x : z); sign by h&1, h&2`), the others the
  4-argument one with `y = 0`. Coordinates `(x+xi)*scaleX + offsetX`, `(z+zi)*scaleZ + offsetZ` (the y offset is not used).
- general 3-D: index `(xi * sizeZ + zi) * sizeY + yi`; the eight-corner lerps are cached per column while the integer y cell is unchanged
  (`yi == 0 || Y != lastY`), which does not change values.

**PerlinNoise(Random r, int levels)**: `levels` ImprovedNoises created in sequence from the same `r`.
`getRegion(values,x,y,z,sx,sy,sz,scx,scy,scz)`: allocate or zero `values`, `f = 1.0; for each level k: noise[k].add(values, x,y,z, sx,sy,sz,
scx*f, scy*f, scz*f, f); f /= 2`. So octave k has *lower* frequency (`scale * 0.5^k`) and amplitude `2^k`. The 8-argument overload
`getRegion(values, int x, int z, sx, sz, scx, scz, d)` calls the 3-D form with `y = 10.0, sizeY = 1, scaleY = 1.0` (the 2-D path).
`getValue(x, y)`: `sum over k of noise[k].noise(x*f, y*f, 0.0) / f`, `f = 1, 0.5, ...`.

**SimplexNoise(Random r)** and **PerlinSimplexNoise(Random r, int levels)**: same offset/permutation construction as ImprovedNoise
(`offsetX/Y/Z` then the 256 shuffle), 12 gradients `{1,1,0},{-1,1,0},{1,-1,0},{-1,-1,0},{1,0,1},{-1,0,1},{1,0,-1},{-1,0,-1},{0,1,1},{0,-1,1},
{0,1,-1},{0,-1,-1}`, `F2 = 0.5*(sqrt 3 - 1)`, `G2 = (3 - sqrt 3)/6`, `fastFloor(x) = x > 0 ? (int)x : (int)x - 1`. `add(values,x,y,sx,sy,scx,scy,noiseScale)`
for xi, yi (x outer): standard 2-D simplex with `perm[..] % 12` gradient picks and the corner terms `t = 0.5 - dx^2 - dy^2; t < 0 ? 0 :
t^4 * dot`, result `values[idx++] += 70.0 * (n0+n1+n2) * noiseScale`. `PerlinSimplexNoise.getRegion(values,x,y,sx,sy,scx,scy,expX[,expY])`
(expY defaults to 0.5): `scx /= 1.5; scy /= 1.5`; allocate/zero (reuse when `values.length >= sx*sy`); `fx = 1.0, fy = 1.0; for each level k:
noise[k].add(values, x,y,sx,sy, scx*fx, scy*fy, 0.55 / fy); fx *= expX; fy *= expY`. Arrays are `xi * sy + yi`.

## 4. Climate and biomes (`BiomeSource`)

- Construction: `temperatureNoise = PerlinSimplexNoise(Random(S * 9871L), 4)`, `downfallNoise = PerlinSimplexNoise(Random(S * 39811L), 4)`,
  `biomeNoise = PerlinSimplexNoise(Random(S * 543321L), 2)` (long multiplication, wraps).
- `getBiomes(x, z, 16-ish sizeX, sizeZ)` (the generator calls it with `chunkX*16, chunkZ*16, 16, 16`; note the noise regions use
  `sizeX` for both sizes, harmless for square calls):
  `T = temperatureNoise.getRegion(.., x, z, n, n, 0.025F, 0.025F, 0.25)`, `D = downfallNoise.getRegion(.., 0.05F, 0.05F, 1/3)`,
  `N = biomeNoise.getRegion(.., 0.25, 0.25, 0.5882352941176471)`. Per column `i = xi*n + zi`:
  `m = N[i]*1.1 + 0.5; t = (T[i]*0.15 + 0.7) * 0.99 + m * 0.01; d = (D[i]*0.15 + 0.5) * 0.998 + m * 0.002;
  t = 1 - (1-t)*(1-t); clamp t, d to [0,1]; T[i] = t; D[i] = d; biome[i] = Biome.get(t, d)` (the constants are `1.0 - 0.01` and
  `1.0 - 0.002` computed in double).
- `getTemperatures(x, z, 16, 16)` (used by the snow pass): same `T` and `N` regions but with exponent `0.25` for T and the same N as above; `t =
  (T*0.15 + 0.7)*0.99 + m*0.01; t = 1-(1-t)^2; clamp` (no downfall).
- **Biome lookup**: `Biome.get(t, d) = TABLE[(int)(t*63.0) + (int)(d*63.0)*64]`, TABLE built once with **floats**:
  `for ti,di in 0..64: TABLE[ti + di*64] = compute(ti/63.0F, di/63.0F)` where
  ```
  compute(t, d):            d = d * t            (float multiply)
    t < 0.1F                 -> Tundra
    d < 0.2F : t < 0.5F -> Tundra ; t < 0.95F -> Savanna ; else Desert
    d > 0.5F && t < 0.7F     -> Swampland
    t < 0.5F                 -> Taiga
    t < 0.97F                -> d < 0.35F ? Shrubland : Forest
    d < 0.45F                -> Plains
    else                     -> d < 0.9F ? Seasonal Forest : Rainforest
  ```
  Biomes (11 used by the overworld): Rainforest, Swampland, Seasonal Forest, Forest, Savanna (a `DesertBiome` subclass but grass-topped),
  Shrubland, Taiga, Desert, Plains, Ice Desert, Tundra. Surface blocks: **grass over dirt for all, except Desert and Ice Desert: sand over sand**
  (set in `Biome.init`). Snow-flagged (`isSnowy`): Taiga, Ice Desert, Tundra (no effect on generation; used by weather/snow rules).
  Base colours (client): Rainforest 588342, Swampland 522674, Seasonal 10215459, Forest 353825, Savanna 14278691, Shrubland 10595616, Taiga 3060051,
  Desert 16421912, Plains 16767248, Ice Desert 16772499, Tundra 5762041; `mutatedColor` (grass/foliage tint source) defaults 5169201, Rainforest 2094168,
  Swampland 9154376, Forest 5159473, Taiga 8107825, Ice Desert and Tundra 12899129. (Golden biome index order in section 11:
  Rainforest 0, Swampland 1, Seasonal Forest 2, Forest 3, Savanna 4, Shrubland 5, Taiga 6, Desert 7, Plains 8, Ice Desert 9, Tundra 10.)
- Tree picker per biome (`pickTree`): default (all others) `nextInt(10) == 0 ? LargeOak : Oak`; **Forest** `nextInt(5) == 0 ? Birch :
  (nextInt(3) == 0 ? LargeOak : Oak)`; **Taiga** `nextInt(3) == 0 ? Pine : Spruce`; **Rainforest** `nextInt(3) == 0 ? LargeOak : Oak`.

## 5. Chunk generation (`OverworldChunkGenerator.getChunk(cx, cz)`)

Constructor (one `Random r = Random(S)`, in this order): `minLimit = PerlinNoise(r,16)`, `maxLimit = PerlinNoise(r,16)`, `main = PerlinNoise(r,8)`,
`sandGravel = PerlinNoise(r,4)`, `stoneDepth = PerlinNoise(r,4)`, `scale = PerlinNoise(r,10)`, `depth = PerlinNoise(r,16)`, `forest = PerlinNoise(r,8)`.
The generator keeps `r` as its working random (it is re-seeded below).

```
getChunk(cx, cz):
  r.setSeed(cx * 341873128712L + cz * 132897987541L)          # long arithmetic
  blocks = byte[32768]
  biomes = getBiomes(cx*16, cz*16, 16, 16);  temps = biomeSource.temperatures   # 16x16, x*16+z
  buildTerrain(cx, cz, blocks, temps);  buildSurfaces(cx, cz, blocks, biomes)
  caves.place(cx, cz, blocks)           # section 7, uses its own Random
  chunk.populateHeightMap()
```
The raw result does not depend on the order chunks are requested (checked by the harness for 64 chunks, forward vs reverse).

### 5.1 Density grid (`generateHeightMap`, 5 x 17 x 5)

`x0 = cx*4, z0 = cz*4`, `sx = 5, sy = 17, sz = 5`, `sc = 684.412` (both horizontal and vertical).
```
scaleBuf = scale.getRegion(buf, x0, z0, 5, 5, 1.121, 1.121, 0.5)            # 2-D path, [xi*5+zi]
depthBuf = depth.getRegion(buf, x0, z0, 5, 5, 200.0, 200.0, 0.5)
mainBuf  = main    .getRegion(buf, x0, 0, z0, 5,17,5, sc/80, sc/160, sc/80)   # [(xi*5+zi)*17+yi]
minBuf   = minLimit.getRegion(buf, x0, 0, z0, 5,17,5, sc, sc, sc)
maxBuf   = maxLimit.getRegion(buf, x0, 0, z0, 5,17,5, sc, sc, sc)
step = 16 / 5 = 3 (integer)
for xi in 0..5: cx3 = xi*3 + 1; for zi in 0..5: cz3 = zi*3 + 1
    t = temps[cx3*16 + cz3];  d = downfalls[cx3*16 + cz3] * t;  w = 1 - d;  w = w*w; w = w*w; w = 1 - w      # humidity factor
    s = (scaleBuf[n] + 256.0) / 512.0;  s *= w;  if s > 1: s = 1
    dp = depthBuf[n] / 8000.0;  if dp < 0: dp = -dp * 0.3
    dp = dp * 3.0 - 2.0
    if dp < 0:  dp /= 2; if dp < -1: dp = -1; dp /= 1.4; dp /= 2; s = 0
    else:       if dp > 1: dp = 1; dp /= 8
    if s < 0: s = 0;   s += 0.5
    dp = dp * 17 / 16.0;  mid = 17 / 2.0 + dp * 4.0;  n += 1
    for yi in 0..17:
        off = (yi - mid) * 12.0 / s;  if off < 0: off *= 4
        lo = minBuf[i] / 512.0;  hi = maxBuf[i] / 512.0;  m = (mainBuf[i] / 10.0 + 1.0) / 2.0
        v = m < 0 ? lo : (m > 1 ? hi : lo + (hi - lo) * m)
        v -= off
        if yi > 17 - 4:  f = (yi - 13) / 3.0F (float);  v = v * (1.0 - f) + -10.0 * f
        grid[i] = v
```
(`n` is the 2-D index `xi*5+zi`, `i` the 3-D index; `downfalls`/`temps` are the 16 x 16 per-column climate of the chunk.)

### 5.2 Trilinear fill (`buildTerrain`)

Cells 4 (x) x 4 (z) x 16 (y, 8 blocks each). For `cellX, cellZ, cellY`: take the 8 corner values `g(cx+{0,1}, cz+{0,1}, cy+{0,1})` (index
`((cellX+dx)*5 + cellZ+dz)*17 + cellY+dy`); per-y-step deltas `(top - bottom) * 0.125`. For `ys in 0..8`: x-edges at z=0 and z=1 start at the
current bottom values; per `xs in 0..4`: z interpolation from the x-edge values `a`(z=0) to `b`(z=1) with delta `(b - a) * 0.25`; per `zs in 0..4`:
value `v` is added `+= delta` after each block. The edges advance with `+= (next - this) * 0.25` per x step and the four corner accumulators with
`+= delta*0.125` per y step (**accumulated floating point**, copy the loop order from `OverworldChunkGenerator.buildTerrain`). Block at
`y = cellY*8 + ys`: `v > 0.0 -> stone`; else if `y < 64`: `temps[col] < 0.5 && y >= 63 ? ICE : WATER`; else air (`col = x*16 + z`, `temps` = the chunk's
adjusted temperature).

### 5.3 Surface (`buildSurfaces`)

Buffers: `sand = sandGravel.getRegion(buf, cx*16, cz*16, 0.0, 16,16,1, 1/32, 1/32, 1.0)` (3-D path, `[x*16+z]`),
`gravel = sandGravel.getRegion(buf, cx*16, 109.0134, cz*16, 16,1,16, 1/32, 1.0, 1/32)` (2-D path, `[x*16+z]`),
`stone = stoneDepth.getRegion(buf, cx*16, cz*16, 0.0, 16,16,1, 1/16, 1/16, 1/16)` (3-D path). `1/32 = 0.03125`.
Loop order is **z outer (`var8`), x inner (`var9`)** with the generator's re-seeded `r`:
```
for z in 0..16: for x in 0..16:
  biome = biomes[x*16 + z]
  isSand   = sand  [x*16+z] + r.nextDouble()*0.2  > 0.0
  isGravel = gravel[x*16+z] + r.nextDouble()*0.2  > 3.0
  depth = (int)(stone[x*16+z] / 3.0 + 3.0 + r.nextDouble()*0.25)
  run = -1;  top = biome.surface;  fill = biome.subsurface
  for y in 127 down to 0:
    if y <= r.nextInt(5):  blocks = BEDROCK                       # drawn for EVERY y
    else b = blocks[..y]
      if b == AIR: run = -1
      elif b == STONE:
        if run == -1:
          if depth <= 0: top = AIR; fill = STONE
          elif y >= 60 and y <= 65:                               # sea level - 4 .. + 1
            top = biome.surface; fill = biome.subsurface
            if isGravel: top = AIR;  fill = GRAVEL
            if isSand:   top = SAND; fill = SAND
          if y < 64 and top == AIR: top = WATER
          run = depth
          blocks[y] = y >= 63 ? top : fill
        elif run > 0:
          run -= 1;  blocks[y] = fill
          if run == 0 and fill == SAND: run = r.nextInt(4); fill = SANDSTONE
```
(`top`/`fill` keep their previous values between columns' stone hits exactly as in the source: they are reset from the biome only inside
the `depth > 0 && 60 <= y <= 65` branch and at the start of each column.) Draw order per column: 3 doubles, then one `nextInt(5)` per y plus
the `nextInt(4)` of the sandstone rule.

### 5.4 Heightmap and sky light of a fresh chunk

`populateHeightMap`: for each column: `h = 127; while h > 0 and OPACITIES[blocks[h-1]] == 0: h--; heightMap[z<<4|x] = h`; and, if the dimension has sky,
sky light is filled from the top: `l = 15; for y from 127 down: l -= OPACITIES[blocks[y]]; if l > 0: skylight[y] = l; stop when l <= 0`.
`OPACITIES` (Block.java): 255 for blocks that are `isSolidRender` (opaque cubes), 0 for the rest, with per-block overrides through
`setLightOpacity`: leaves 1, water and ice 3 (see `Block` constructors in the reference). `lightGaps` only queues light updates (see 9).

## 6. Order of calls that matter for the climate

`getChunk` reads `biomeSource.temperatures/downfalls` right after `getBiomes` (the 16 x 16 arrays), and `generateHeightMap` reads the same arrays.
Because `populateChunk` also calls `getBiome(x,z)` (1 x 1) and `getTemperatures`, those shared buffers are overwritten between chunk generations in
the real game; nothing depends on stale content because every `getChunk` refetches first. A port can compute the climate per call.

## 7. Caves (`CaveWorldCarver` over `Generator.place`)

Radius `range = 8` chunks. For chunk `(cx, cz)`:
```
r.setSeed(S);  l1 = r.nextLong() / 2 * 2 + 1;  l2 = r.nextLong() / 2 * 2 + 1
for sx in cx-8..=cx+8: for sz in cz-8..=cz+8:                        # x outer
    r.setSeed(sx * l1 + sz * l2 ^ S)                                  # (sx*l1 + sz*l2) ^ S, long
    place(sx, sz)
place(sx, sz):
  n = r.nextInt(r.nextInt(r.nextInt(40) + 1) + 1);  if r.nextInt(15) != 0: n = 0
  repeat n:
    x = sx*16 + r.nextInt(16);  y = r.nextInt(r.nextInt(120) + 8);  z = sz*16 + r.nextInt(16)      # doubles
    tunnels = 1
    if r.nextInt(4) == 0:  carveTunnel(x,y,z, width = 1.0F + r.nextFloat()*6.0F, yaw 0, pitch 0, tunnel -1, count -1, ratio 0.5);  tunnels += r.nextInt(4)
    repeat tunnels:
      yaw = r.nextFloat() * PI * 2;  pitch = (r.nextFloat() - 0.5F) * 2.0F / 8.0F;  width = r.nextFloat() * 2.0F + r.nextFloat()
      carveTunnel(x,y,z, width, yaw, pitch, 0, 0, ratio 1.0)
```
`carveTunnel(cx,cz,blocks, x,y,z, baseWidth, yaw, pitch, tunnel, count, ratio)` is long (the loop with float state `yawDelta`, `pitchDelta`, a private
`Random(r.nextLong())`, the branch split at `tunnel == split` into two child tunnels, the early outs by distance, the bounding-box water check
that aborts a carve when any water (`FLOWING_WATER` or `WATER`) is inside the box, and the ellipsoid carve). **Port it line by line from
`CaveWorldCarver.carveTunnel`** with the float/double mix kept (`MathHelper.sin/cos` table, `(float)PI`, `1.0F` factors). Facts worth knowing:
only STONE, DIRT, GRASS are replaced; below `y < 10` the hole becomes **FLOWING_LAVA** (id 10) instead of air; when the carved block was GRASS and the
block below is dirt, the dirt becomes grass; the Y range is clamped to 1..120; a tunnel with `tunnel == -1` is a "room" (one step, `var55`).
Caves run **before** the heightmap is built and before population, in the raw chunk. They do not add ravines (none exist in b1.7.3).

## 8. Population (`populateChunk(cx, cz)`, exact order)

`bx = cx*16, bz = cz*16`. `biome = biomeSource.getBiome(bx + 16, bz + 16)` (**one column, the south-east corner, decides everything biome-dependent**).
`FallingBlock.fallImmediately = true` for the duration. Seeding:
```
r.setSeed(S);  a = r.nextLong() / 2 * 2 + 1;  b = r.nextLong() / 2 * 2 + 1;  r.setSeed(cx * a + cz * b ^ S)
```
Then, drawing from this one `r` (all feature calls take `r`; coordinates are `bx + nextInt(16) (+8)`, y, `bz + nextInt(16) (+8)`, drawn in x, y, z order):
1. `nextInt(4) == 0` -> water lake at `(bx+nextInt(16)+8, nextInt(128), bz+nextInt(16)+8)`.
2. `nextInt(8) == 0` -> `(x+8, y = nextInt(nextInt(120)+8), z+8)`; lava lake only if `y < 64 || nextInt(10) == 0` (the second draw only when `y >= 64`).
3. 8 x dungeon at `(+8, nextInt(128), +8)`.
4. 10 x clay patch (size 32) at `(+0.., nextInt(128), ..)` (no +8 from here to ore, ore uses plain `bx + nextInt(16)`).
5. 20 x dirt vein (32, y 128), 10 x gravel vein (32, 128), 20 x coal (16, 128), 20 x iron (8, y `nextInt(64)`), 2 x gold (8, 32), 8 x redstone (7, 16),
   1 x diamond (7, 16), 1 x lapis (6, `nextInt(16) + nextInt(16)`). Order and counts exactly as listed; no sand/gravel beach patches (not in b1.7.3).
6. Trees: `k = (int)((forest.getValue(bx * 0.5, bz * 0.5) / 8.0 + r.nextDouble() * 4.0 + 4.0) / 3.0)` (the `nextDouble` is drawn here);
   `n = 0; if r.nextInt(10) == 0: n += 1`; Forest `n += k + 5`; Rainforest `n += k + 5`; Seasonal Forest `n += k + 2`; Taiga `n += k + 5`; Desert, Tundra,
   Plains `n -= 20` (Swampland, Savanna, Shrubland, Ice Desert: nothing). Repeat n times: `x = bx + nextInt(16) + 8`, `z = bz + nextInt(16) + 8`, `tree = biome.pickTree(r)`,
   `tree.prepare(1.0, 1.0, 1.0)`, `tree.place(world, r, x, world.getHeight(x, z), z)`.
7. Yellow flowers: Forest 2, Seasonal Forest 4, Taiga 2, Plains 3 (`PlantFeature`, y = `nextInt(128)`).
8. Tall grass (meta 1; Rainforest meta 2 when `r.nextInt(3) != 0`, the draw only happens in Rainforest, before the position draws): Forest 2, Rainforest 10, Seasonal
   Forest 2, Taiga 1, Plains 10.
9. Desert: 2 x dead bush.
10. `nextInt(2) == 0` red flower; `nextInt(4) == 0` brown mushroom; `nextInt(8) == 0` red mushroom (each at `(+8, nextInt(128), +8)`).
11. 10 x sugar cane (reeds), `nextInt(32) == 0` pumpkin patch, Desert 10 x cactus.
12. 50 x water spring `LiquidFall(FLOWING_WATER)` at `y = nextInt(nextInt(120) + 8)`; 20 x lava spring at `y = nextInt(nextInt(nextInt(112) + 8) + 8)`.
13. Snow: `temps = getTemperatures(bx + 8, bz + 8, 16, 16)`; for `x in bx+8..bx+24`, `z in bz+8..bz+24` (x outer):
    `y = world.getPrecipitationHeight(x, z)` (scan from 127 down for the first block that `blocksMovement()` or is liquid, return `y + 1`; 0 if none);
    `t = temps[(x-bx-8)*16 + (z-bz-8)] - (y - 64) / 64.0 * 0.3`; place SNOW_LAYER (id 78, `setBlock`, non-quiet) iff `t < 0.5 && y > 0 && y < 128
    && air(x,y,z) && material(y-1).blocksMovement() && material(y-1) != ICE`. Water surfaces freeze only in the terrain step (ICE at y 63), not here.

Features (all in `net.minecraft.world.gen.feature`; read the file when porting, draw order is the order in the source):
- **Lake** (`LakeFeature`): `x -= 8, z -= 8; while y > 0 && air: y--; y -= 4`; `blobs = nextInt(4) + 4`; each blob: 6 doubles `a,b,c` (`nextDouble()*6+3`, `*4+2`, `*6+3`),
  centre `(nextDouble()*(16-a-2)+1+a/2, nextDouble()*(8-b-4)+2+b/2, nextDouble()*(16-c-2)+1+c/2)`; the 16x16x8 mask. A shell check
  (`y >= 4 && liquid` or `y < 4 && !solid && not this liquid` -> abort), then fill (`y >= 4` air, else liquid), dirt under air at `y>=4` with sky light > 0 becomes grass,
  lava lakes get a stone rim with `nextInt(2)` draws above y 4. Uses `setBlockQuietly`.
- **Dungeon**: sizes `nextInt(2)+2` twice, cavity checks, wall scan count 1..5, carve with `setBlock` (non-quiet), cobblestone/mossy (`nextInt(4) != 0` on the floor ring), two
  chest attempts of 3 tries, 8 loot rolls (`nextInt(11)` table, items per source), spawner type `nextInt(4)`: Skeleton / Zombie / Zombie / Spider.
- **Vein / Clay**: the elongated ellipsoid walk of `VeinFeature` / `ClayPatchFeature` with `MathHelper.sin` (float table) and `nextFloat() * PI`; ores replace STONE only, clay replaces SAND
  only and only starts in water (`material(x,y,z) == WATER`).
- **PlantFeature / TallPlantFeature / DeadBush / Cactus / Sugarcane / Pumpkin**: 64 / 128 / 4 / 10 / 20 / 64 tries of `dx = nextInt(8) - nextInt(8)` (4 for y, 4 for sugarcane xz), with the per-block `canSurvive`
  rules (plants: `(actualLight >= 8 || y >= heightmap)` and soil grass/dirt/farmland; dead bush sand; mushrooms `actualLight < 13` and a solid-render block below; reeds: soil grass/dirt with water
  at a side-neighbour of the soil, or reeds below; cactus: sand/cactus below and no solid side neighbour; pumpkin: grass below).
- **Trees**: `TreeFeature` (oak: height `nextInt(3)+4`), `BirchTreeFeature` (`nextInt(3)+5`, leaves/log meta 2), `PineTreeFeature` (`nextInt(5)+7`, meta 1), `SpruceTreeFeature` (`nextInt(4)+6`, meta 1), and
  `LargeOakTreeFeature` (own `Random` seeded `r.nextLong()`, height `5 + nextInt(12)`, branch math with `Math.sin/cos/pow`, `prepare(1,1,1)` sets 12 / cluster height 4 / scale 1 / density 1). The small
  trees check the box for non-air non-leaves, the soil, turn the soil to dirt, place leaves with the corner coin flip (`nextInt(2)`), then the trunk. Leaves only replace non-`isSolidRender` blocks.
- **LiquidFall** (springs): needs stone above and below and exactly 3 stone sides + 1 air side; then `setBlock` + an immediate `tick` (`world.doTicksImmediately`): the flow cascade runs inside the populate.

## 9. World side effects population depends on (what the port must model)

- `setBlock` (non-quiet) = `setBlockQuietly` + `onBlockChanged` -> `neighborChanged` on the six neighbours. `setBlockQuietly` = `WorldChunk.setBlockAt`: writes the id, **resets metadata to 0**,
  runs `onRemoved(old)`, updates the heightmap, queues light updates, **runs `onAdded(new)`**. `setBlockWithMetadataQuietly` likewise with the metadata.
- Light: the light-update queue is only processed by `World.doLightUpdates()` (called by the world tick). Population never calls it, so **during generation light is only what
  `populateHeightMap` and `WorldChunk.updateHeightMap` set directly** (column fill from the top, 15 down by opacity, below a newly opaque block; block light is always 0 - the goldens'
  block-light bytes are all zero). The real game interleaves ticks between chunk loads, so in-game results of the three light-dependent rules (lake dirt->grass `getLight(SKY) > 0`, flowers,
  mushrooms) depend on timing; the harness defines the reference as "no light update processed". Decision: record in `docs/decisions/pending/wg-beta-0.md`.
- `World.getHeight(x, z)` = chunk heightmap value, 0 if the chunk is not loaded. `getPrecipitationHeight` scans blocks (see 8.13).
- `FallingBlock.fallImmediately` makes sand/gravel with air/water/lava/fire below fall at once via `setBlock` (dungeon carving and lake edits can trigger it). Liquids: `onAdded` of lava checks
  neighbouring water (turns into obsidian/cobblestone, a `fizz` that draws two `nextFloat` from `World.random`); `scheduleTick` with `doTicksImmediately` runs the tick at once with `World.random`.
- **`World.random` is an unseeded `new Random()` in b1.7.3** (fizz, flowing lava `nextInt(4)` in `FlowingLiquidBlock.tick`, drops of broken plants), so the real game is not reproducible in lava spreading.
  The harness seeds it with `world.random.setSeed(S)`; the Rust port seeds its own `JavaRandom` the same way for the parity test (a port detail of slice 8).
- Tile entities: dungeon chests (`ChestBlockEntity`, 27 slots, items per the loot table) and spawners (`EntityId`, `Delay 20`). Entities are not created by population in b1.7.3.

## 10. Chunk load and populate order (`ChunkCache.loadChunk`)

Loading chunk `(x,z)` generates it (`getChunk`), inserts it, then populates, in this order, every chunk that became ready and is not yet populated: `(x,z)` if `(x+1,z+1)`, `(x,z+1)`, `(x+1,z)` exist;
then `(x-1,z)` if `(x-1,z+1)`, `(x,z+1)` exist; then `(x,z-1)` if `(x+1,z-1)`, `(x+1,z)` exist; then `(x-1,z-1)` if `(x,z-1)`, `(x-1,z)` exist. A populate of `(x,z)` can modify chunks `x..x+1, z..z+1`
(features start at `+8` and reach 15 further). The result is therefore a function of the *load order*; the harness order is section 11.

## 11. Harness, goldens, evidence

- `tools/oracle_beta/run_harness.py` compiles `tools/oracle_beta/src/Beta173Harness.java` against the named jar, remaps it to official names and runs it against Mojang's original `client.jar` (JDK 8), twice, in
  separate JVMs; the outputs must be byte-identical. Stored in `oracle/golden/beta173/` on Azure (`~/mc-rs/`) and Oracle (`~/mc-rs/`), with `MANIFEST.sha256`; never copied off, never committed.
  Run it: `python3 -I tools/oracle_beta/run_harness.py --ref ~/mc-rs/reference/beta173 --tools ~/mc-rs/tools/bin --jdk17 ... --jdk8 ... --golden ~/mc-rs/oracle/golden/beta173`.
- Seeds `42`, `8675309`, `-4172144997902289642`; dumped window = chunks x, z in [-4, 3] (64 per seed). Populated run: a fresh `World(EmptyWorldStorage, Dimension 0, S)`, `world.random.setSeed(S)`, load chunks
  x in [-5, 4] outer, z in [-5, 4] inner by `world.getChunkAt(x, z)` (100 chunks; exactly 100 resident afterwards), dump the 64 inner ones (all populated).
- Formats (big-endian): **raw** `B173RAW1`, i64 seed, i32 x0, z0, nx, nz, then per chunk (x outer, z inner) i32 cx, i32 cz, 32768 blocks, 256 heightmap bytes (`z<<4|x`), 256 biome bytes (`x*16+z`,
  indices in section 4), 256 f64 temperatures and 256 f64 downfalls (raw bits, `x*16+z`; the adjusted climate values). **pop** `B173POP1`, i64 seed, i32 x0, z0, nx, nz, i32 loadLo, i32 loadN, per chunk
  i32 cx, cz, 32768 blocks, 16384 metadata nibbles, 256 heightmap, i32 length + an uncompressed NBT compound `{TileEntities: list}`. **light** `B173LIT1`, header like raw, per chunk i32 cx, cz, 16384 sky, 16384 block.
- Determinism: two runs identical on Azure, and the Oracle VM produced the same hashes (JDK 8 both). SHA-256:

```
7ad5e05daad801be2c0dc7a720be483d4e0d226b03bed14af467cd8fb728fa36  b173-s-4172144997902289642-raw.golden
cdb8181f600e5f81d58dafe2fb4392c2ffbcfb1176c9957967eb43fc826cd61e  b173-s-4172144997902289642-pop.golden
682235ae42de9b22da4e72b69eb5b335eed1a9b6600f92f226ec4212735ff012  b173-s-4172144997902289642-light.golden
dd5a5531e2591ac3233f90c714ab8cf1bcaa6a665adc009f88e14d47f8b6af14  b173-s42-raw.golden
aea57bc3c8afbc3ef7c739c3809ecf2e5b65462c56e0749a949adab75e94aa4f  b173-s42-pop.golden
2db97b8696e99eb3397050a2e958c236831c45d7a008e8bcb5579f5d4ed78dea  b173-s42-light.golden
55f8bd614544261a52c25e27a164a24a8c955f15069bfadf20f3039092920b05  b173-s8675309-raw.golden
5d099c0de2316ece7fad82cd6618c29d8887b8d16cff8e9d06dbca976d28cc00  b173-s8675309-pop.golden
10cdb28c9cd7e8ad6178edf8d3374fe5d259e9b48b033bdfcfed38a93653c3f1  b173-s8675309-light.golden
```
- Sanity read of the goldens: seed 42 is Forest / Rainforest / Seasonal Forest only; 8675309 has Desert, Plains, Shrubland, Forest; the third has Seasonal Forest, Plains, Desert; dungeons with chests and spawners
  (Zombie, Skeleton) and ores appear in the populated files; block light is zero everywhere.

## 12. Notes for slice 8

- Raw parity first (noise, climate, density, surface, caves are all pure functions of `S` and the chunk): the `raw` file also carries the climate and biomes, so the climate can be tested alone.
- The populated parity needs the 100-chunk load order of section 11, the world side effects of section 9 (neighbour notifications, `fallImmediately`, `doTicksImmediately` lava/water ticks, the sky-light model,
  `World.random` seeding) and the three lighting-dependent rules. Dungeon chests must match slot by slot (the NBT in the pop file).
- Differences from our 1.6.4 overworld (so the Beta mode must not reuse our carver/surface/trees): water surface at y 64 (top block 63), terrain bounded 0..127, bedrock rule `y <= nextInt(5)`, sandstone under
  sand, the 11 climate biomes and the SE-corner population biome, trees by the forest noise, no ravines/villages/mineshafts/strongholds/temples, no emerald/modern ores, different dungeon loot and chest table.

## 13. Findings of WG-BETA-1 (the port)

- The port reproduces raw chunks, populated chunks (blocks, metadata, height map, tile entities) and sky light of all goldens bit for bit (`mc-core/src/beta/tests.rs`).
- **`IS_SOLID_RENDER[LEAVES]` is true** during generation: `LeavesBlock.isSolidRender()` returns `!culling` and the `Block` constructor fills the array before `culling`
  is assigned. Consequences: tree leaf passes (`!IS_SOLID_RENDER[getBlock]`) never overwrite leaves, mushrooms may stand on leaves, snow layers sit on leaves; the
  light opacity of leaves stays 1 (`setOpacity`).
- Logs and leaves flag the leaves around a removed block (`onRemoved`: radius 4 / 1, metadata bit 8); the flag is part of the dumped metadata.
- The populate order of `ChunkCache.loadChunk` (section 10) is reproduced exactly; no read left the 100 loaded chunks.
