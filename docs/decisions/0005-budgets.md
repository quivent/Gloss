# 0005 Budget revisions after the first measurements

**Date:** 2026-12-04 · **Status:** accepted · **Spec:** §7 · **Evidence:** `docs/bench/2026-12-04-core-full.md`

| Budget | Was | Now | Why |
| --- | --- | --- | --- |
| B5 | daemon RSS ≤ 16 MB | phys_footprint ≤ 16 MB, RSS reported | RSS counts the clean, file-backed snapshot pages of 20 open documents (28 MB), which the kernel can drop at will. Footprint is the memory charged to the process (6.0 MB). |
| B8 | ≤ 2 ms core at 10 MB | ≤ 1 ms per MB core; ≤ 50 ms write → screen | Proving that nothing above an append changed requires hashing every byte, which reads the whole snapshot. Measured 6.4 ms at 10 MB and 38.7 ms at 50 MB. Skipping the check could show a stale document. |
| B12 | ≤ 600 tokens | also ≤ 5% of a full read for a realistic spec | Both measured: 129 tokens, 2% for a 24 KB spec. A bare 2.5 KB task list comes out at 20% and is reported as is. |
| B2 | ≤ 4 MB including a 2 MiB render cache | ≤ 4 MB | The core keeps no render cache. Windows are rendered on request, with about 0.6 MB of transient heap. |
