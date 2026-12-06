# Outline navigation and scroll restoration

**Accepted product design.** History and zooming out serve different purposes in a freely scrollable outline. An editor can have a caret in one bullet while the user reads another.

| Action | Where the viewport lands |
|---|---|
| Back or Forward | Restore what was visible when the user left that **history entry**, including the position within its top row. Restore its editing target and selection independently. An off-screen caret can stay off screen while the user reads or scrolls. |
| Zoom out (one level or via breadcrumb) | Find the target page along the `ZoomOrigin` ancestor chain; if found, restore the child entry point from that visit at its saved screen height (within scroll limits) and keep outer levels intact. Otherwise (e.g. after `Ctrl+P`, link jump, or restart), normalize to the nearest visible ancestor if collapsed; keep the page's remembered viewport if that target row is already fully on screen, or place it around the upper third of the viewport. |
| Reopen a page on restart | Restore its last reading position, including the offset within the top visible row. |
| Resume editing | If the editor has focus, the first input at the restored caret brings it into view and applies the edit there. A click into a different bullet establishes a new editing target. |

## What to remember

- For each history visit, save the top visible row and how far into that row the viewport starts. This also applies to a partly scrolled header, the first body row at zero offset, and paragraphs taller than the viewport. Two visits to the same page can have different anchors.
- For each zoom-in from a visible bullet, push `{ parent, entry, up, screen_y }` onto the `ZoomOrigin` chain, recording the entry bullet's identity in that parent (for mirrors, that exact occurrence) and its signed distance from the viewport top. Zooming out to any ancestor in the chain restores that ancestor's entry bullet and pops down to it without discarding outer origins; zooming out through an intermediate unvisited ancestor preserves any outer origin whose `parent` is still an ancestor of the target page.
- After `place_returned_child` (or `restore_scroll`) commits the restored top, keep `title_scroll` synchronized and suppress `settle_title` snapping until the user actually moves the viewport.
- Save the editing target (text or note) and caret or selection separately. If an anchor disappears after a move, deletion, filter or collapse, use a nearby surviving visible row, such as the ancestor that now hides it. Clamp to the available page bounds. If the editing target has been deleted, drop that editing target.
- Keep large-outline height refinement viewport-centered and scrollbar-quiet: seed uncached rows with fast character/newline estimates, prioritize refining rows immediately above and below the viewport first, measure any unmeasured row on demand before scrolling upward across its top boundary so upward scrolling never jumps, and do not wake or drift the overlay scrollbar from background refinement alone.

## Acceptance examples

1. Leave the caret in row 20, scroll to row 200, and open a link. Back restores the view at row 200. Scrolling continues there. Typing with the editor focused returns to the caret in row 20 and edits it.
2. With the same off-screen caret, zoom into row 20 using the keyboard. Back restores the view at row 200. Zooming out instead shows row 20 in its parent.
3. Zoom into a bullet at the lower edge of a viewport containing wrapped paragraphs. Zooming out shows the bullet at that edge again, including after actual row heights replace estimates. An insertion above it can change its row number while preserving its place on screen.
4. Drill down `Home → A → B → C`, then click `A` in the breadcrumb. `A` restores `B` at `B`'s pre-zoom screen position, and zooming out again to `Home` still restores `A` at `A`'s pre-zoom screen position.
5. Jump directly to a deep node `C` via `Ctrl+P` (never having visited `B` or `A`) and zoom out to `B` and `A`. Each unvisited parent places the returned row (or its collapsed visible ancestor) near the upper third of the viewport rather than snapping to the very top or bottom edge, and upward scrolling from there never jumps across wrapped paragraphs.
6. Leave midway through a paragraph taller than the viewport. Back restores the visible part of the paragraph. Repeat from a second position on the same page and verify that Back and Forward each restore their respective visit.
