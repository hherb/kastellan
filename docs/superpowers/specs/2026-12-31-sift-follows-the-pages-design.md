# A sift goes through the pages of its search

Approved by the operator 2026-12-31 ("build it with 5 pages and half the time left").

## Why

A search returns one page of its hits. Since PR 1156 a sift's summary names the call for the next page, and
the planner makes it. In that PR's two mail campaigns a sift took a median of about 75 s for a page of 50, and
the next sift began a median of about 160 s after the end of one that had kept something and had a next page
(23 such gaps in four world runs; some hold other searches too). So the time goes to the planner, which
also miscopied one such call and three times sifted page 1 again.

## Goals

- One `sift` call goes on to the next page of its search by itself.
- Nothing runs unreviewed: each page's search is a reviewed plan of its own, and so are each page's reads.
- The planner, the answer's table and a later turn can still tell when a search was not gone through to its end.

**Not goals:** going on inside a page that the read cap (`KASTELLAN_SIFT_MAX_READS`) cut short; a parameter with
which the planner asks for pages; following the pages of a scrapbook.
**Anti-goals:** a sift that spends the whole task on newsletters; one that re-issues a call with side effects.

## Approaches

| | What | Why (not) |
| --- | --- | --- |
| **A (chosen)** | Code follows the pages, within limits | Removes the planner turns between pages, the miscopied call and the wrong page |
| B | The planner asks with `"pages": n` | Depends on the model using it |
| C | `limit` 200 and a read cap of 200 | Almost no code, but the planner nearly always writes 50, and a poor search costs five minutes before anyone sees that it kept nothing |

## The rules

1. **When a sift goes on** (changed 2027-01-01, see the end). All of: the page was gone through to its end, it kept at least one item (a sift that begins inside a page counts
   what the sifts it continues kept) or is the search's own first page, there is a page after it, no planner step holds that page already, the sift has taken fewer than `KASTELLAN_SIFT_MAX_PAGES`
   pages (default 5, from 1 to 20; 1 is one page, as before), and the time allows it.
2. **The time.** The pages after the first may take half of the time that was left when the sift started. A page is
   begun only when the longest page so far would still fit in what is left of that half. A page once begun is
   finished, so a slow one can overrun. A task without a deadline has only the page limit.
3. **Which calls.** Only `mail.search` and `mail.list_messages`: reads that page a list. Any other result that has a
   `next_cursor` is offered to the planner as before, never called again by code.
4. **One list.** The pages a sift fetched continue the listed step's own list: `from` and `next_from` count
   on through them, so a sift that stopped part way through page 3 is continued with `from`, as ever, and
   a sift with a new criterion over the same step begins at page 1 again. A page already fetched by a sift is
   used again, not fetched again.
5. **One scrapbook, one summary.** New keys: `pages` (how many, from 2 on), `pages_stopped` (why the page after the
   last one was not begun: `kept_nothing`, `page_limit`, `time`, `failed`, `blocked`) and `more_pages: true` (the
   search has pages this sift did not look at). `next_page` stays as it is.
6. **When something goes wrong on a later page**, the rows kept so far are written. A search that fails or is blocked
   ends the sift at the end of the page before (`pages_stopped`). Reads that are blocked end it at the start of
   their page (`stopped: "blocked"`, `next_from`). A reviewer's escalation or an operator's cancel ends the turn, as for any plan;
   the rows are stored, but the sift leaves no summary, so after an approval the planner sifts again from page 1.
7. **The note under a table** says "the search has further pages that were not gone through", and a turn's record keeps
   `more_pages` for each scrapbook (parts 1 and 2 of issue 1157; part 3 stays open). A sift of the same question that
   began the next page speaks for the pages after it. When a table joins two questions over one search, the one that
   went through fewer of its pages gets a line of its own.
8. **The class.** A page used again keeps the class of the call that fetched it, and from there on the sift's rows and
   calls have at least that class.

## What it changes for security

One planner call can now lead to 5 searches and 5 plans of up to 64 reads. The bound per task grows by at most that
factor and is still set by the operator. The search repeated is one the planner made and review passed, with
nothing changed but the cursor, which the tool wrote; it is reviewed again before it runs.

## How it is judged

`kbench` mail, seeds 1301 and 1302, against `20261230T131332-full-c2` (PR 1156). Beside the score: how many sifts took
more than one page, and what was left of the time.

## Changed 2027-01-01: an empty first page is not the end (issue 1164)

Rule 1 stopped a sift at the first page that kept nothing, also when that was page 1. In the three mail campaigns
after PR 1163 the planner's first search was often "invoice" by rank, received mail only, 50 hits a page; its sift kept
0 of 50, and the planner dropped the search as noise.

**What the pages really hold**, by replaying those searches on the two worlds (14 received invoices in each; how many
different ones have a mail on pages 1, 2, 3, 4; one with a reminder or a forwarded copy can count on two pages):

| search | 1301 | 1302 |
| --- | --- | --- |
| "invoice" by rank, `from_me: false` (6 of the empty first pages) | 0, 11, 1, 3 | 0, 11, 1, 3 |
| the same by date | 0, 3, 1, 2 | 2, 2, 3, 2 |
| the same by rank, `attachment_name: "invoice"` | 1, 11, 0, 3 | 2, 10, 0, 3 |

**The rule now:** a page that kept nothing ends the sift, except the search's own first page when the page limit allows a
second. The time rule holds for the second page as for any. Two empty pages end the sift with `kept_nothing`.

- "The search's own first page" is a listed call without a `cursor`. A later page the planner listed itself, or one a
  continued sift begins at, ends the sift when it is empty, as before.
- With `KASTELLAN_SIFT_MAX_PAGES=1` an empty page still says `kept_nothing`, not `page_limit`, which would tell the
  planner to fetch the next page itself.
- A first page that lists no hit at all is empty in the same way, and the second is looked at (found in the review of
  PR 1170: looking for the page a sift begins at counted the page after it as passed, so such a sift ended at once).
- **The cost** is one page for a search that really is poor: by the campaigns before this change, 17 to 54 s in
  `mail.no_answer`, where it happened one to four times a run (measured with it: 22 and 58 s, below).
- **Not chosen:** ordering by date (it spreads the invoices over more pages, see the table, and the order is the
  planner's to choose); only telling the planner that page 1 is not the whole search (another planner turn, and the
  prompt already offers `next_page`); going on past an empty page anywhere (it costs every good sift a page at its end).

**Measured** (mail campaign `20270101T093054-full-c2`, seeds 1301 and 1302, inkling): six sifts met an empty first page
and went on.

| question | kept, page by page | ended by |
| --- | --- | --- |
| `mail.currently_due` 1301 | 0, 11, 1 | time |
| `mail.currently_due` 1302 | 0, 11, 1, 3, 1 | page limit |
| `mail.paid` 1302, first sift | 0, 0 | `kept_nothing` |
| `mail.paid` 1302, second sift | 0, 5 | time |
| `mail.no_answer` 1301 | 0, 0 | `kept_nothing` |
| `mail.no_answer` 1302 | 0, 0 | `kept_nothing` |

- Both `mail.currently_due` runs began with the very search that used to end at 0 of 50. 1302 now lists all 14 received
  invoices, 1301 twelve.
- The second page that brought nothing cost 22 and 58 s in `mail.no_answer` (right in both worlds) and 120 s in
  `mail.paid` 1302. There the page holds 11 invoices, but the criterion asked for paid ones.
- **No gain in the score is shown.** Mail is 0.643, for 0.750 in PR 1166's campaign as merged; kbench cannot tell them apart
  (difference 0.107, interval -0.143 to 0.429). Three questions differ. `mail.paid` 1301, right before and wrong now, met
  no empty first page. `mail.no_answer` 1302 is right again, after broken JSON. `mail.currently_due` 1302, right before,
  is incomplete: with all invoices found, one planner turn thought for 292 s, and no time was left for the receipts.
  (This first said that the refusal of that turn's reply cost the 292 s. It cost the 21 s of the re-ask: issue 1165.)
- `mail.currently_due` 1301 was incomplete as before: the planner looked for the receipts without a sift, one page
  deep, and they are on page 2 (issue 1169).
