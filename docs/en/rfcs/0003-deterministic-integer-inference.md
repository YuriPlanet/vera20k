# RFC 0003: Deterministic integer inference

[简体中文](../../zh-CN/rfcs/0003-deterministic-integer-inference.md)

| | |
| --- | --- |
| RFC version | 0.1.0 |
| Status | Draft |
| Extends | [RFC 0001](0001-wasm-extension-modules.md), API `vera:sim@1.1`, `vera:sim@1.2` |
| Created | 2026-12-19 |

## Summary

A simulation module, typically a bot (RFC 0001 section 6j), can evaluate a small quantized neural network through five imports. The network is a model package: a data file that holds a closed graph of integer operators, its weights and the bounds that prove no step overflows. The engine checks the package when the match loads and evaluates it with integer arithmetic whose every step is specified here, so every machine computes the same bytes, as it does for module code. The model is data. The engine runs no code from it.

## Motivation

A bot that learns its policy offline now has to run the network inside its own Wasm module. The operation budget (500,000 per frame, RFC 0001 section 15.4) then pays for every multiply-add of the interpreted or compiled module code, which limits a bot to models of a few thousand parameters per decision. The same arithmetic done by the engine costs a fraction of that, and a fixed integer specification keeps it deterministic across platforms and browsers.

This is not a native plugin (RFC 0001, Non-goals): the engine carries the only implementation of a closed operator set, as it carries the only implementation of every action, and nothing outside the sandbox is loaded. Nothing in the interface depends on how the engine computes a result. An implementation may compute it any way that yields the same bytes.

## Design

### 1. Imports

Each module uses one import version. Version 1.1 adds four inference imports to 1.0. Version 1.2 retains them and adds `infer_submit_at`. All rules for `infer_submit` apply to both submission calls unless specified otherwise.

| Function | Signature | Semantics |
| --- | --- | --- |
| `infer_info` | `(model: i32, out: ptr, cap: i32, len_out: ptr) -> i32` | Write the model's `InferInfo` (appendix) to `out` and its length to `len_out`. A record longer than `cap` writes only the length and returns `Refused`. |
| `infer_run` | `(model: i32, rows: i32, in: ptr, in_len: i32, out: ptr, cap: i32) -> i32` | Evaluate `rows` input rows now and write the output rows to `out`. |
| `infer_submit` | `(model: i32, rows: i32, in: ptr, in_len: i32, ticket_out: ptr) -> i32` | Queue `rows` input rows and write a ticket (`u32`) to `ticket_out`. The result can be taken in the next frame. |
| `infer_submit_at` | `(model: i32, rows: i32, in: ptr, in_len: i32, k: i32, ticket_out: ptr) -> i32` | Version 1.2 only. Submit at F for F+k, with 1 ≤ k ≤ 60. |
| `infer_take` | `(ticket: i32, out: ptr, cap: i32) -> i32` | Write the result once at F+k. Earlier calls return `Refused`, expired, unknown or consumed tickets return `Gone`. |

- `model` is the index of the model in the module's `vera.models` section (section 3), from 0.
- Rows are packed, row-major and little endian. A request row is the elements of the model's input value; a response row is the model's outputs one after another, each in its own type (`i8`, `i16`, or `i32` for a logits head), as `infer_info` reports. `in_len` must be exactly `rows` request rows; `out` receives exactly `rows` response rows. A module computes the length it needs from `infer_info`. A `cap` below it returns `Refused` and writes nothing; for `infer_take` the ticket stays valid.
- A result is fixed when it is submitted. It arrives in frame F+k whatever the machine, and its bytes equal those `infer_run` would return for the same rows. The module cannot ask whether a result is ready.
- The original call uses k=1. Discard unused tickets after the module phase of F+k. Reject an invalid k or a deadline outside signed 32-bit frames with `Refused`.
- Tickets count per module slot from 1 and are saved with it (section 5).
- When a module stops or is disabled, its queued requests are discarded, as its orders are (RFC 0001 section 3).
- `vera_init` can call only `infer_info`, and `on_rules` none of the five: the others return `Unsupported` there. `on_decide` can call `infer_info` and `infer_run`; `infer_submit` and `infer_take` there are invalid arguments, as other writes are.

**Status**

| Case | Status | Imports |
| --- | --- | --- |
| Success | `Ok` | all |
| Unknown, discarded or already taken ticket | `Gone` | `infer_take` |
| `model` names an optional model that the match does not bind | `NotFound` | `infer_info`, `infer_run`, `infer_submit` |
| Called where it is unavailable (above) | `Unsupported` | all |
| `rows` is 0 or above `max_rows`; `in_len` is not `rows` whole rows; the frame's work or byte limit would be exceeded; an `Embedding` index lies outside its table | `Refused` | `infer_run`, `infer_submit` |
| `cap` below the output length | `Refused` | all but `infer_submit` |
| Before F+k | `Refused` | `infer_take` |
| `model` is not below the section's entry count; a pointer or length outside module memory | invalid argument: the module stops | all |

**Costs.** As for every host call (RFC 0001 section 15.2), each import costs 50 operations, also where it returns `Unsupported`, and copies cost one operation per byte copied. Evaluation costs `ceil(rows · work / 4096)`, where `work` is the model's static work per row: `K × outputs` for each `Linear` and the elements read for every other original operator, from the shapes alone (`InferInfo.work`). `infer_run` and `infer_submit` both charge it; `infer_take` charges only its copy. `infer_info` charges its record's length also when `cap` is too small to receive it. A call that `infer_run` or `infer_submit` accepts counts its request and response bytes toward the frame's byte limit; `infer_take` counts none, and a refused call counts nothing. Before copying its input, a call whose work would pass the per-frame limit of its module returns `Refused` without stopping the module, as an order over the frame's limit does. An `Embedding` index is checked after the input is copied and charged, before evaluation is charged or the request is queued. Running out of operations stops the module as usual. Charges are independent of time.

| Limit (per module slot, per frame) | Value |
| --- | --- |
| Rows per call (`max_rows`) | 64 |
| Static work, all calls | 8,000,000 |
| Static work of `infer_run` calls | 1,000,000 |
| Input plus output bytes | 64 KiB |
| Bytes of requests waiting to be taken | 128 KiB |

Each due frame also admits at most 8,000,000 work and 64 KiB of combined input and output. Outstanding work is capped at 16,000,000 with at most two tickets of k > 1. Exceeding a limit returns `Refused`. A bounded CPU queue may evaluate snapshots early. At the deadline a missing result is recomputed synchronously from the same bytes. Timing never affects charges or status.

These costs and limits are fixed within a minor version and may be adjusted in the next minor version, once measured.

### 2. Model packages

A model package is a file in the player's `Bots` folder, named like a bot file but ending in `.scim`. It is at most 32 MiB. Its identity is the SHA-256 of the whole file. A match embeds at most 8 distinct packages and 64 MiB of them.

A package holds (appendix, "Model package"): the graph's values with their types, lengths and real scales (data for the module, which the engine never reads), every operator's parameters (weights, biases, rescale multipliers and shifts, tables), which values are the outputs and, for every operator, the proof items the loader must reproduce (section 4.6). The loader checks every rule of section 4 independently of what the package claims and refuses a package that breaks one. A refused package refuses the match, naming the seat and the file.

### 3. Declaring and binding models

A module declares the models it uses in a `vera.models` custom section (appendix). Each entry gives a logical name and the structural interface the module was built for: the package format and arithmetic contract versions, the request row's type and length, each output's type and length, and whether the model is optional. It gives no weights, scales or digest, so a bot can be paired with different packages without changing its bytes or its code digest.

The launch binds each declared model of a seat to a file and its SHA-256: `(seat, logical name, file, sha256)`. A launch, a room and a replay header carry these bindings beside the seat's bot file. Before the match starts, every machine reads each bound package from its `Bots` folder and checks its digest, its interface against the declaration and its rules (section 2). A missing or different file, a package whose interface does not match, or a required model without a binding refuses the match, naming the seat and the file. An optional model without a binding answers `NotFound`, on every machine alike. Packages cannot change during a match.

A module that imports an `infer_*` function without a `vera.models` section fails to load. A module without either is unaffected.

### 4. Arithmetic

Values are signed integers with symmetric quantization: zero point 0, weights `i8` per output channel, activations `i8` or `i16` per tensor. There is no floating point. A model is a graph of values: value 0 is the request row, every operator writes one new value and reads only earlier ones, and the response row is the values the package lists as outputs. An `i32` value is only ever the output of a logits head, and no operator reads it. Every value, and the response row, holds at most `2^31 − 1` bytes; the loader computes sizes and sums of lengths in 64-bit integers, so a package loads or is refused alike on 32-bit and 64-bit machines.

#### 4.1 Ranges

- **Input range.** Every operator accepts the full range of its input type, `[-128, 127]` and `[-32768, 32767]`, including the minimum. Bounds use `A_max` = 128 for `i8` and 32768 for `i16`.
- **Output saturation.** Every rescale and every `ResAdd` saturates to the narrow symmetric range, `[-127, 127]` or `[-32767, 32767]`. The input range and the output saturation are separate rules.

#### 4.2 Operators

| Operator | Definition | Rules the loader checks |
| --- | --- | --- |
| `Linear` | `acc_o = Σ_k x_k · w_{o,k} + b_o`, exactly, with `i32` bias added once; then rescale (4.3) to `i8` or `i16` per output channel, or output `acc_o` as `i32` (logits head). `x` is `i8` (W8A8) or `i16` (W8A16) | `1 ≤ K ≤ 262,144`. Unsegmented: every row `Σ_k |w_{o,k}| · A_max + |b_o| ≤ 2^31 − 1`. Otherwise segmented (4.5). An `i32` head is unsegmented and has exactly one weight scale |
| `Embedding` | Row `x[c]` of a table of `i8` or `i16` rows, `c` a column of the request row | The index must be in the table, else the request is refused (section 1) |
| `MaskedSum` | `x` holds `N` rows of `F` elements; `s_j = Σ_{r: mask_r ≠ 0} x_{r,j}`, where the mask is `N` consecutive elements of an earlier value; then one rescale (4.3) per operator to `i8` or `i16` | `1 ≤ N ≤ 4,096`; `|s| ≤ N · A_max ≤ 2^27` |
| `Concat` | The elements of its parts (1 to 1,024 values), in order | Same type |
| `ResAdd` | `sat(a + b)` in `i32` | Same type, length and scale; `|a + b| ≤ 65,536` |
| `ReLU` | `max(0, x)` | |
| `LUT_i8` | `table[x + 128]`, 256 `i8` entries (for GELU, SiLU, tanh) | `i8` input |
| `Softmax_int` | `m = max(x)`; `d_i = m − x_i`; `e_i = LUT[min(d_i >> ds, 255)]`; `y_i = (e_i · 32767) / Σe` (unsigned division). Output `i16`, scale 1/32767 | `1 ≤ D ≤ 4,096`; `LUT` is 256 `u16` with `LUT[0] ≥ 1`; `ds = 0` for `i8` input, `0 ≤ ds ≤ 8` for `i16`; `Σe ≤ 268,431,360` |
| `LayerNorm_int` | `i8` input. `μ = div(Σx, D)`; `var = div(Σ(x − μ)², D)`; `σ = isqrt(var + 1)`; `c_i = x_i − μ`; `q_i = div(c_i · γ_i, σ)`; `z_i = q_i + β_i`; `y_i = rescale(z_i)` with one `(M, n)` per operator, to `i8` or `i16` | `1 ≤ D ≤ 4,096`; `γ` is `i16` per element, full range; `β` is `i32` per element with `|β| ≤ 2^30`, so `|z| ≤ 1,082,097,664`; `Σ(x − μ)² ≤ 266,342,400`; `σ ∈ [1, 255]` |

`div` is truncating division (4.4). `isqrt(v) = floor(sqrt(v))`.

Format 1 uses contract 2 exactly when any of the following operators occurs. Other graphs retain contract 1. The declaration and `InferInfo` report the package contract.

- `BatchMatMul` multiplies row-major [B,R,K] by [B,K,C] without broadcasting. Dimensions are positive and lengths must match exactly. The left operand is i8 or i16, the right i8. Every partial sum fits i32 because the loader requires K ≤ 262144 and K·A_max(left)·128 ≤ 2147483647. Apply one shared rescale (4.3) to i8 or i16. Work is B·R·C·K.
- `Gather` copies one element per static zero-based index, preserving type. Indices may repeat and must be in range. Work equals output length.
- `GroupLinear` and `GroupLayerNorm` apply the original operator independently to G equal contiguous groups with shared parameters. G > 0 divides both lengths. Prove one group and charge G times its work.
- `MaskedSoftmax` applies `Softmax_int` per such group. A mask covers one group (shared) or the full input. Zero means negative infinity, excluded from both maximum and denominator. Masked outputs are zero, including fully masked groups. Prove one group and charge the full score length.

#### 4.3 Rescale

```
input:  acc (i32, or a segmented sum), M ∈ [1, 65535], n ∈ [1, 62], output i8 or i16
rule:   (M, n) is normalized: M ≥ 32768 unless n = 62
if acc == 0: y = 0
else:
    a   = |acc|                                   (unsigned; i32::MIN is safe)
    mag = (a · M + 2^(n−1) − [acc < 0]) >> n      (unsigned shift)
    mag = min(mag, 127 or 32767)                  (before narrowing)
    y   = acc < 0 ? −mag : mag
```

The result equals `floor((acc · M + 2^(n−1)) / 2^n)` saturated: ties round toward +∞. Normalization gives each scale one representation (`M = 32768, n = 15` is the identity). Intermediate values stay below `2^62`.

#### 4.4 Division

`div(a, b) = sign(a) · (|a| / b)` for `b ≥ 1`: truncation toward zero by unsigned division. The bounds guarantee `b ≥ 1`.

#### 4.5 Segmented dot products

A `Linear` operator may declare a segment length: at most 65,536 terms for `i8` input and 256 for `i16`, so that each segment's partial sum stays within `2^30`. Each segment sums in `i32`; segments add exactly in a wider integer without rounding; the bias is added once; the sum is rescaled (4.3). Because every partial sum of a row is bounded by `Σ|w| · A_max`, the result does not depend on the order of summation.

#### 4.6 Bounds

The loader proves each operator's bounds from the package's own numbers with `A_max` of the full input range (4.1). The package records the same proof, per operator, as a list of items `(key, value, limit)`: the largest value the operator's parameters let an intermediate reach, and the most the rule allows. They are the dot product length and the row bound of an unsegmented `Linear`; the segment length, count and largest segment bound and the wide sum of a segmented one; the largest rescale product; `N · A_max` of `MaskedSum`; `2 · A_max` of `ResAdd`; the differences, sum and numerator of `Softmax_int`; and the sums, square root and `255 · |γ| + |β|` of `LayerNorm_int` (appendix, "Model package"). The loader refuses a package where an item's value passes its limit or whose recorded items differ from the ones it proves, item for item and in order.

#### 4.7 Requirements on implementations

- Every implementation gives the same bytes as the scalar reference for every package and input. Results must not depend on batch size, the order of rows, or the order in which a row's terms are summed.
- No step may saturate before its definition does, read out of bounds, depend on signed overflow, on a shift by the operand width or more, on signed division or remainder, or on floating point.

### 5. Saves, the state hash and replays

- A save embeds each bound package once, by digest, beside the module bytes, so loading needs no `Bots` folder (RFC 0001 section 6j).
- Each module slot saves the digest of the package bound to each model it declares, its next ticket and its waiting requests (ticket, model, rows, frame and input bytes), not their results: these are recomputed after loading. Store k−1 as a byte, zero for older saves. Hash and checksum it with the submission frame. Revalidate both frame budgets and queue limits on load.
- The state hash and the multiplayer sync check cover each slot's bindings, next ticket and waiting requests. A slot that binds no model and never queued a request adds nothing, so games without models hash as before.
- A replay records the bindings with the bot seats and checks the files as a launch does. Replays and saves without models play and load as before.

## Alternatives

- **Model in a custom section of the bot.** Bot modules are limited to 8 MiB, and a different model would change the bot's code digest.
- **An `open` call.** Static declaration and launch binding let every machine check every package before the match and refuse it with a message, instead of a module stopping mid-match.
- **`vera:unstable/infer`.** The five imports could live in an unstable interface (RFC 0001 section 12) instead of `vera:sim@1.2`: only the import module name changes, the ABI does not. The maintainers choose.

## Unresolved questions

- The byte layouts of `InferInfo` and of the model package are drafts.
- The costs and limits of section 1 are initial values until measured.
- Which call counts a queued request's response bytes toward the frame's byte limit: `infer_submit` (as now), so a frame cannot queue more than it could evaluate, or `infer_take`. Whether `infer_info` should charge its record's length when `cap` is too small (as now) or only the length it writes.
