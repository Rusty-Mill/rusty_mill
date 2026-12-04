---
category: Fixed
changelog: Mill Board card dialog no longer overflows sideways and clips its left edge.
---
## 2026-12-02 - Mill Board card dialog fits its width

- **Fixed:** the card dialog's grid column and the Target/Parent/Waits-on rows sized to their content, so long fields pushed the dialog wider than its 600px box and the browser scrolled it sideways (labels cut off at the left). The column is now `minmax(0,1fr)`, the rows wrap, and the text boxes fill the column.
