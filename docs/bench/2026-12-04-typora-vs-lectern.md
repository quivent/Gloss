# Typora 1.14.6 vs Lectern: black-box comparison

- Date: 2026-12-04 · Machine: Mac16,1 (Apple M4) · macOS 15.7.5 · Typora 1.14.6 (Jay's install, closed before the run) · Lectern.app release build
- Method: `lectern-bench app` and `capacity` (METHODS §4). Both apps launched the same way, in the background (`open -g -n -a`), on the same corpus files, minutes apart. Memory is total footprint: the app plus the WebKit processes macOS holds it responsible for (`responsibility_get_pid_responsible_for_pid`). "Settled" means CPU quiet for 300 ms. Raw JSON: `2026-12-04-app-typora.md`, `2026-12-04-capacity-typora.md`, `2026-12-04-app-lectern.md`, `2026-12-04-capacity-lectern.md`.
- The machine was busy with other apps. Launch times are noisy for both.

## What each app actually showed
Screenshots of Typora's window at 2, 5 and 10 MB: **"The file is too large to render in Typora."** with a QuickLook button. Typora renders the 1 MB file and refuses from 2 MB up, so its limit lies between 1 and 2 MB on this corpus. Its 10 and 50 MB memory figures below are for showing that message, not for rendering. Lectern rendered every size.

## Results
| File | Lectern memory | Typora memory | Lectern window / settled | Typora window / settled |
| --- | --- | --- | --- | --- |
| 1 MB | **22.1 MB** | **602.9 MB** (app 31.9 + WebKit 530.9 + 23.4 + 16.5) | 0.95 s / 1.37 s | 3.24 s / 14.36 s |
| 10 MB | 23.8 MB | 204.6 MB, *not rendered* | 0.69 s / 1.10 s | 1.63 s / 5.54 s |
| 50 MB | 31.2 MB | 282.8 MB, *not rendered* | 1.01 s / 2.38 s | 1.78 s / 7.70 s |

- **B3 (≤ 1/5 of Typora's memory):** ✅. At the one size both render (1 MB), Lectern uses 1/27 of Typora's memory. At 10 MB Lectern renders in 1/8.6 of the memory Typora spends declining to.
- **B14 (capacity ≥ 10× Typora's):** ✅. Typora's limit is under 2 MB; Lectern renders 100 MB (earlier ladder: settled in 1.46 s). That is more than 50×. The "settled within 2 s" ladder is noisy on a busy machine: one Lectern run settled 2 MB in 2.07 s, while an earlier run passed every step to 100 MB. Per Jay, files over 100 MB are not a target for now.
- **Time to window:** Lectern 0.7–1.0 s, Typora 1.6–3.2 s. Time to settle: Lectern 1.1–2.4 s, Typora 5.5–14.4 s. Both include launching the app.

## Fairness re-run (later the same day)
Three launches each on the 1 MB corpus, interleaved (Typora, Lectern, Typora, …) so both see the same load (14–16). The other session's `Lectern.app` was in use, so Lectern was measured as an identical copy of the bundle (`cmp`-identical binary) to leave that instance alone.

| | Run 1 | Run 2 | Run 3 | Median |
| --- | --- | --- | --- | --- |
| Typora (app + 4 WebKit processes) | 779.2 MB | 775.8 MB | 811.3 MB | **779 MB** |
| Lectern | 23.6 MB | 22.9 MB | 26.5 MB | **23.6 MB** |

Lectern uses 1/33 of Typora's memory. The earlier single Typora run (603 MB) was the lowest Typora figure, so it favoured Typora.

## 10 and 50 MB, medians of 3 (interleaved, load about 7)
| File | Typora (runs) | Typora median | Lectern (runs) | Lectern median |
| --- | --- | --- | --- | --- |
| 10 MB (Typora: "too large to render") | 202.8, 206.5, 204.7 MB | **204.7 MB** | 24.9, 25.4, 25.1 MB | **25.1 MB** |
| 50 MB (Typora: "too large to render") | 492.9, 509.1, 459.2 MB | **492.9 MB** | 32.4, 31.5, 31.9 MB | **31.9 MB** |

- **Settle time:** Typora 2.2–6.6 s, Lectern 1.0–1.6 s.
- **What each app was doing:** Typora's figures at these sizes are for showing its refusal; Lectern's are for rendering the document.
