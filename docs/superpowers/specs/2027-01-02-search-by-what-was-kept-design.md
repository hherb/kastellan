# What settles a kept item is searched by the item's number (issue 1169)

**Date:** 2027-01-02. **Status:** built in the PR that carries this file; the operator chose the order
(after issue 1165, with one mail campaign for both).

## The problem

"Which invoices are still to be paid" needs two lists: the invoices, and the messages that say one was paid. Since
PR 1170 the planner finds the invoices. It then looks for the payments with a search of its own for words like "paid"
or "receipt", reads one page, and has answered that the archive holds no receipt at all. In both kept worlds it holds
four for the received invoices.

## Where the receipts are

The searches replayed, read only, on the two kept worlds (1301 and 1302; received mail only, 50 hits a page; how many
of the four receipts are on each page):

| search | page 1 | page 2 | page 3 |
| --- | --- | --- | --- |
| `paid OR payment OR receipt`, by rank | 0 and 0 | 4 and 4 | 0 and 0 |
| `receipt`, by rank | 0 and 0 | 1 and 1 | 3 and 3 |
| `payment received`, by rank | 4 and 4 | 0 and 0 | 0 and 0 |
| `payment OR paid`, by date | 1 and 1 | 1 and 1 | 0 and 0 |
| all 14 invoice numbers joined with `OR`, by rank | 4 and 4 | 0 and 0 | 0 and 0 |
| the same, by date | 4 and 4, of 21 hits in all | no such page | |

A word finds first the mail that *talks about* receipts (by rank), or spreads the receipts over the years (by date).
The numbers find exactly the mail about these invoices. By date the search is by words only, so nothing else is in the
result, and it has one page.

**In the campaigns** (inkling, 26 runs of `mail.currently_due` since 2026-12-28): two were right, and both had searched
by all 14 numbers. Most runs named fewer numbers, one a search, or none.

## Three ways

1. **The prompt says that the second half needs a `sift` too.** A sift goes on to page 2 by itself, so it would find
   them. It costs two or three pages of sorter calls (60 to 130 s each) after the invoices have used up half of the time.
2. **The search result says in words that it has a next page.** It stops the false "nowhere in the archive", but finds
   nothing by itself. Half of it is taken: the prompt says what a `next_cursor` means. The result itself is not changed,
   because a tool's output is data to the planner, not a place for directions.
3. **Search by the numbers that were kept.** *Chosen.* One search, one page, no noise, and a `sift` over it is short.

## What changes

`prompts/agent_notebook.md` only:

- At `keep_if`, where it already says to find the other messages with a search of their own: by every number or
  reference from the `rows`, in one query, in `mail.search` by date.
- At "Check your coverage": a result with a `next_cursor` is one page, and proves of nothing that it is not there.

It holds for any pair of lists with a shared reference (an order and its delivery, a booking and its cancellation), not
for invoices alone. Where the items have no number, the old way stays.

## Accepted

- The numbers must be in the `rows`. The prompt already asks for the invoice's number among the `fields`. A sift that
  kept more than 20 items shows the first 20.
- A message that holds the number need not say what it seems to: a reminder and a forwarded copy hold it too. The
  planner or a `sift` still reads the hits.

## How it is measured

One mail campaign, seeds 1301 and 1302, against `20270101T093054-full-c2` (PR 1170). Beside the score: in how many of the
four payment questions the planner searched by all the numbers it had, and how many receipts it found. The campaign
covers issue 1165 too.
