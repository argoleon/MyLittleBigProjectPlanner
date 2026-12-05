# ADR 0001: Gantt rendering on layered canvases

- Status: accepted
- Date: 2026-12-04
- Work package: L12 Gantt, story L12-US01 (#326–#329)
- Specification: §7 (Gantt), §17 (in-house components on canvas with an accessible keyboard layer), §19 (5,000 rows, smooth scrolling; RGAA 4 / WCAG 2.1 AA), §22 (risk: in-house Gantt underestimated)

## Context

The Gantt is built in-house: no commercial or GPL library fits the MIT license, and the free ones are too limited (§7). It must show up to 5,000 rows and their finish-to-start dependencies with smooth scrolling at four scales (day, week, month, quarter), be edited with the mouse (move, resize, link) and the keyboard, take its colors from the Material 3 theme in light and dark modes, and come with an equivalent table view.

The workload heatmap (L08-US06) already draws on one canvas over a native scroller. The Gantt has more shapes (bars, summaries, milestones, arrows crossing many rows) and interactions (hover, dragging, a focus moving at every key), so the rendering approach was prototyped and measured before building the feature (§22).

## Decision

**Canvas, in layers, over a native scroller.** `GanttEngine` (`web/projects/ui/src/lib/gantt/gantt-engine.ts`) is framework-agnostic; the `ui-gantt-timeline` component only hands it its inputs.

- **Scrolling stays native.** A scroller holds an empty spacer as large as the whole timeline (rows × row height, days × day width); the browser scrolls it with the wheel, touch, the keyboard and its scrollbars. The canvases sit over its visible part and are redrawn on its `scroll` event, at most once per animation frame. No scroll emulation: momentum, accessibility of the scrollbars and the browser's own optimizations come for free.
- **Four layers**, bottom to top: `grid` (row bands and lines, the column lines, the two header rows of the scale), `links` (dependencies), `bars` (project summaries, ticket bars with their progress, milestone diamonds) and `overlay` (today's line, and from L12-US03 and L12-US05 the hover, the dragging ghost and the focus). A change redraws only the layers it touches: a new header format redraws `grid`, and the frequent interactions to come (hover, dragging, keyboard focus) will redraw `overlay` alone, never 2,000 dependencies.
- **Only what is in view is drawn.** The rows in view follow from the scroll and the row height, the days from the scroll and the day width (constant at a scale, so that dates and pixels map linearly); header ticks are cut for the visible days only. A dependency is kept when its rows may cross those in view (a linear pass over 2,000 dependencies takes a few microseconds), then dropped when its route lies outside the visible days.
- **Batched drawing.** Shapes of one kind go into one `Path2D` (all bars, all progress fills, all diamonds, all arrows), filled or stroked once with one color.
- **Planning dates as day numbers.** A date is the number of days since 1970-01-01, counted on the calendar alone (`Date.UTC` serves as a calendar, labels are formatted in UTC): no time zone or daylight saving change ever moves a ticket by a day (§7).
- **Theme.** Colors come from the `--mat-sys-*` and `--app-gantt-*` tokens, fonts from the `--mat-sys-label-*` typescale; sizes from `--app-gantt-row-height` and `--app-gantt-week-width`. A hidden probe resolves them at runtime (`getComputedStyle` turns `light-dark()` and nested variables into colors a canvas understands); they are read again when the color scheme or the application's `data-theme` changes, and once the fonts are loaded. Canvases are sized in device pixels for sharp lines.
- **Hit testing by geometry.** The row under the pointer follows from its height, the shape from the row's dates: a constant-time computation (`hitTest` in `gantt-geometry.ts`), with the bar's edges within 6 px for resizing. No hidden color-picking canvas to keep in sync.
- **Text.** The canvas draws only the scale's labels. Tickets' keys, titles, dates and assignees go in the DOM table beside the timeline (L12-US02): readable by assistive technologies, selectable, translated, sharp at every zoom, and virtualized like the canvas rows.
- **Accessibility layer** (L12-US05): a DOM grid of the rows in view (ARIA `grid`, roving tabindex, a live region saying the focused row's key, title, dates and assignee), sharing the timeline's scroll, with keyboard shortcuts to move, resize and link; the canvas stays `aria-hidden`. The equivalent table view is a `mat-table` with virtual scrolling. As built: the table part beside the timeline is that grid (`gantt-keys.ts` maps the keys); the engine outlines the focused row (`setFocus`), brings it into view (`revealRow`) and shows a move made with the keys as the same ghost as a drag (`preview`), saved through the drop's flow; dependencies are listed, added and removed in a dialog rather than drawn.

**Measured, not assumed.** `just gantt-bench` runs a Playwright benchmark, with deterministic synthetic data, at each scale. It first ran on a page never shipped; since #348 it opens the real Gantt page with a mocked API, and the CI's front-end job fails when its medians miss the gate (see [CI](../developer-guide/ci.md#gantt-rendering-benchmark)). Moving it to the real page found the table part beside the timeline growing as high as all its lines, so drawing all of them: fixed by bounding the chart's row, and guarded by an end-to-end test (`web/e2e/gantt.spec.ts`).

## Results

Reference machine: Intel Core i5-13420H laptop, 30 GB, Docker Desktop on Linux (6 CPUs for the containers), Chromium 158 headless, viewport 1600 × 900, device pixel ratio 1. 5,000 rows (100 projects), 2,000 dependencies. Draw times are the engine's, per frame; the interval is between animation frames while scrolling one step per frame.

| Scale | First frame (ms after navigation) | First draw (ms) | Draw p50 (ms) | Draw p95 (ms) | Draw max (ms) | Frames | Interval p95 (ms) | Intervals over 25 ms | Long animation frames | Rows drawn (max) | Dependencies drawn (max) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| week | 108.5 | 10 | 0.3 | 0.5 | 1 | 321 | 16.7 | 0 | 0 | 25 | 93 |
| day | 67.2 | 7.9 | 0.3 | 0.4 | 1 | 406 | 16.7 | 0 | 0 | 25 | 48 |
| month | 69.3 | 9.5 | 0.2 | 0.4 | 0.8 | 303 | 16.8 | 0 | 0 | 25 | 114 |
| quarter | 61.6 | 11.5 | 0.2 | 0.4 | 1.3 | 286 | 16.8 | 0 | 0 | 25 | 121 |

Every scrolled frame is drawn in about a millisecond, far under the 16 ms budget: the browser keeps 60 frames per second (intervals of 16.7 ms, none dropped, no long animation frame). The first draw (8 to 12 ms here, about 16 ms on a GitHub runner) includes reading the theme once; the target is for scrolling. On a 4-CPU GitHub runner, scrolled frames take at most 2 ms. At most 25 of the 5,000 rows, and about a hundred of the 2,000 dependencies, are drawn in a frame. Light and dark modes were checked on the benchmark's screenshots.

## Alternatives considered

- **SVG** (one element per bar and arrow): simple to style and to hit-test, but 5,000 rows and 2,000 paths mean tens of thousands of nodes; virtualizing them recreates DOM nodes while scrolling, with layout and style costs per frame, and long arrows crossing the view must still be clipped by hand. Kept for small charts (burndown, velocity), not for the Gantt.
- **DOM** (absolutely positioned `div`s, as many web Gantts do): the same node count problem as SVG, worse for arrows (drawn with rotated borders or an SVG overlay anyway), and every theme change restyles thousands of nodes.
- **One canvas**: simpler, but every hover, dragging step or focus move would redraw the whole timeline and its dependencies; layers cost a little memory (four canvases the size of the view) for that.
- **WebGL**: much faster for hundreds of thousands of shapes, but text, rounded shapes, dashes and crisp one-pixel lines become our job, with a heavier code base. The 2D canvas leaves ample room at the target size.
- **OffscreenCanvas in a worker**: drawing off the main thread, but the data and every interaction would cross a message channel, for frames that already take a millisecond. To reconsider only if rows grow by an order of magnitude.
- **Emulated scrolling** (wheel events turned into an offset): full control, but it loses momentum, scrollbars and keyboard scrolling, and needs its own accessibility. The native scroller and its spacer cost nothing.
- **Existing libraries**: commercial or GPL ones (DHTMLX Gantt, Bryntum, Syncfusion) are incompatible with the MIT license; permissive ones (Frappe Gantt, SVG) lack virtualization, multi-project grouping and dependency lag.

## Consequences

- The Gantt's drawing code is ours: geometry and time axis are pure functions with unit tests (`gantt-time.spec.ts`, `gantt-geometry.spec.ts`), the engine is tested on a recording canvas (`gantt.spec.ts`), and the benchmark guards the performance.
- Everything a user reads or operates must also exist outside the canvas: the table part (L12-US02), the keyboard grid layer and the table view (L12-US05). The canvas is never the only way to reach information.
- New colors go through `--app-gantt-*` tokens in `_app-tokens.scss`, never into the engine.
- The benchmark's synthetic data stays out of the shipped bundles: since #348 it runs on the real Gantt page, its API mocked, and the benchmark page is removed.
