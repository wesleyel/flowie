# Outline navigation and scroll restoration

**Accepted product design.** History and zooming out serve different purposes in a freely scrollable outline. An editor can have a caret in one bullet while the user reads another.

| Action | Where the viewport lands |
|---|---|
| Back or Forward | Restore what was visible when the user left that **history entry**, including the position within its top row. Restore its editing target and selection independently. An off-screen caret can stay off screen while the user reads or scrolls. |
| Zoom out one level | Show the bullet for the page just left in its parent. If that bullet was visible when zooming in from this parent, put it at its previous height on the screen, within the parent's scroll limits. Without that position (for example, after opening a link), scroll just enough to show the bullet. |
| Reopen a page on restart | Restore its last reading position, including the offset within the top visible row. |
| Resume editing | If the editor has focus, the first input at the restored caret brings it into view and applies the edit there. A click into a different bullet establishes a new editing target. |

## What to remember

- For each history visit, save the top visible row and how far into that row the viewport starts. This also applies to a partly scrolled header, the first body row at zero offset, and paragraphs taller than the viewport. Two visits to the same page can have different anchors.
- For a zoom-in from a visible bullet, remember its identity in the parent outline and its signed distance from the viewport top. A mirror points to a particular occurrence in that outline.
- Save the editing target (text or note) and caret or selection separately. If an anchor disappears after a move, deletion, filter or collapse, use a nearby surviving visible row, such as the ancestor that now hides it. Clamp to the available page bounds. If the editing target has been deleted, drop that editing target.
- As row heights settle, keep the chosen anchor at its restored screen position. Once the user scrolls again, their new position takes precedence.

## Acceptance examples

1. Leave the caret in row 20, scroll to row 200, and open a link. Back restores the view at row 200. Scrolling continues there. Typing with the editor focused returns to the caret in row 20 and edits it.
2. With the same off-screen caret, zoom into row 20 using the keyboard. Back restores the view at row 200. Zooming out instead shows row 20 in its parent.
3. Zoom into a bullet at the lower edge of a viewport containing wrapped paragraphs. Zooming out shows the bullet at that edge again, including after actual row heights replace estimates. An insertion above it can change its row number while preserving its place on screen.
4. Leave midway through a paragraph taller than the viewport. Back restores the visible part of the paragraph. Repeat from a second position on the same page and verify that Back and Forward each restore their respective visit.
