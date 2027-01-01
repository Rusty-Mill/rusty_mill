---
category: Fixed
changelog: Mill Board tab: a click on the top edge of the picked card's highlight picks that card, not the one above.
---
## 2027-01-01 - Mill Board highlight edge picks its own card

- **Fixed:** the picked card's highlight reaches `OVERSCAN` above its row, but only the row was a hit target, so a click on that overhang picked the card above. The highlight bar now carries the card's hit id (card #2021).
