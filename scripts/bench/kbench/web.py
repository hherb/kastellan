"""The web pages that state the web's facts, and the one form every page is written in.

A page is a title and paragraphs. `html_page` writes them as plain ASCII HTML with a newline after
every element and a blank line between paragraphs, because the web workers' extractor joins text
nodes without adding separators: two paragraphs written on one line would read as one run of words.
There are no tables and no links. A page that names another gives its address as text, with the token
`URL` where the server's address belongs (`webserver` fills it in).

Where each fact stands:

    gazetteer/<place>.html          a landmark: its kind, the day it opened, who operates it
    <org key>/about.html            an operator: trading since, permit. Any other organisation: neither
    <org key>/prices.html           a tariff's current price and the day it took effect
    <org key>/prices-<year>.html    each older price of a "revised" tariff
    feefinder/<item>.html           two organisations' prices for one item; for a "disputed" tariff
                                    the price before the current one, last checked before it changed
    council/works-report-<year>.html  the long document: a summary with budgeted totals, then a
                                    chapter per ward with what was budgeted and spent

The first paragraph of every page states no value: a search hit shows it as the snippet. Wording that
varies is drawn from a stream named for the page, "web.page.<path>", so no page's words move another's.
"""
from __future__ import annotations

import html as html_lib
import re
from dataclasses import dataclass
from datetime import timedelta
from typing import Sequence

from .facts import Graph
from .forms import fmt_amount, fmt_date
from .rng import Stream
from .webfacts import CATEGORIES, COUNCIL, WARDS, Report, Tariff, WebFacts

# Stands for the server's address ("http://[::1]:18712") in a page that names another page.
URL = "{{BASE}}"
# The longest address `URL` can stand for: the server listens on the IPv6 loopback address, and no port
# has more than five digits. A text that names a page is measured with this in the token's place.
LONGEST_BASE = "http://[::1]:65535"

# The sites that belong to no organisation.
GAZETTEER, FEEFINDER, COUNCIL_SITE = "gazetteer", "feefinder", "council"
FEEFINDER_NAME = "Fee Finder"
GAZETTEER_NAME = "Regional Transport Gazetteer"

# A chapter's filler paragraphs are written until each is this long, which puts a report's text between
# 70 and 95 KiB: past the 64 KiB at which the daemon hands a result over in parts, and inside the 100 KiB
# at which the fetch tool cuts a page.
_FILLER_PARAGRAPH = 620
_NUMBER_WORDS = ("one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
                 "twelve")


@dataclass(frozen=True)
class Page:
    path: str  # "gazetteer/port-ellery.html"
    site: str  # the first part of the path
    title: str
    paragraphs: tuple
    role: str  # "fact" | "long" | "shadow" | "filler"


def page(path: str, title: str, paragraphs: Sequence[str], role: str) -> Page:
    return Page(path, path.split("/")[0], title, tuple(paragraphs), role)


def slug(name: str) -> str:
    """The name as a part of a path: lower case, every run of other characters one hyphen."""
    return re.sub("[^a-z0-9]+", "-", name.lower()).strip("-")


def html_page(title: str, paragraphs: Sequence[str]) -> str:
    """The one skeleton: a title, a heading that repeats it, and a paragraph element for each paragraph."""
    lines = ["<!DOCTYPE html>", '<html lang="en">', "<head>", '<meta charset="utf-8">',
             "<title>{}</title>".format(html_lib.escape(title)), "</head>", "<body>", "<article>",
             "<h1>{}</h1>".format(html_lib.escape(title)), ""]
    for paragraph in paragraphs:
        lines += ["<p>{}</p>".format(html_lib.escape(paragraph)), ""]
    lines += ["</article>", "</body>", "</html>"]
    text = "\n".join(lines) + "\n"
    text.encode("ascii")  # a page with anything else is a mistake of a template
    return text


def html(found: Page) -> str:
    return html_page(found.title, found.paragraphs)


def text(found: Page) -> str:
    """What a reader sees: the title and the paragraphs, a blank line between them."""
    return "\n\n".join((found.title,) + found.paragraphs)


def record(found: Page) -> dict:
    """A page as a world keeps it on disk and as the server and the search read it."""
    return {"path": found.path, "site": found.site, "title": found.title, "role": found.role,
            "text": text(found), "html": html(found)}


def address(path: str) -> str:
    """The address of a page, as a page states it in its text."""
    return "{}/{}".format(URL, path)


def _stream(graph: Graph, path: str) -> Stream:
    return Stream(graph.seed, "web.page." + path)


# --- the gazetteer -------------------------------------------------------------------------------

_LANDMARK_LEADS = (
    "This gazetteer entry describes the {kind} at {place}, one of the transport landmarks of the region.",
    "The {kind} at {place} has an entry in this gazetteer because travellers ask about it so often.",
    "Among the transport landmarks of the region, the {kind} at {place} is one of the better known.",
)
_LANDMARK_NOTES = (
    "Travellers reach it on foot from the town square, and the waiting room is open in all weathers.",
    "The building has been repainted more than once, and the old timetable board is kept in the hall.",
    "A small kiosk sells tea beside the entrance, and the staff are glad to give directions.",
    "Local schools visit each spring, and the guides show the children how the signals work.",
    "The forecourt was widened some years ago so that coaches can turn without reversing.",
)


def landmark_path(place: str) -> str:
    return "{}/{}.html".format(GAZETTEER, slug(place))


def _landmark_pages(graph: Graph, web: WebFacts) -> list:
    out = []
    for mark in web.landmarks:
        path = landmark_path(mark.place)
        stream = _stream(graph, path)
        out.append(page(path, "{} {}".format(mark.place, mark.kind), (
            stream.pick(_LANDMARK_LEADS).format(kind=mark.kind, place=mark.place),
            "The {} at {} opened on {}.".format(mark.kind, mark.place, fmt_date(mark.opened)),
            "It is operated by {}.".format(mark.operator.name),
            stream.pick(_LANDMARK_NOTES),
        ), "fact"))
    return out


# --- the organisations' own sites -----------------------------------------------------------------

_OPERATOR_LEADS = (
    "{org} carries passengers across the region, and this page says who we are.",
    "This page introduces {org} to travellers who have not used our services before.",
    "{org} is a transport operator of the region. A few words about us follow.",
)
_OTHER_LEADS = {
    "utility": ("{org} supplies households and small firms across the region, and this page says who we are.",
                "This page introduces {org} to customers who have just moved into the region."),
    "trade": ("{org} works for households and small firms across the region, and this page says who we are.",
              "This page introduces {org} to customers who have not hired us before."),
}
_ABOUT_NOTES = (
    "Our staff answer questions at the counter, by letter and by telephone.",
    "We are a small team, and most of us have lived in the region all our lives.",
    "We take part in the regional open day every year and enjoy meeting our customers there.",
    "Suggestions are welcome; the notice board in our office shows what became of earlier ones.",
)
_ABOUT_CLOSINGS = (
    "Thank you for reading, and do get in touch if anything on this site is unclear.",
    "The other pages of this site say how to reach us and what is new.",
    "For anything this page does not answer, our contact page says how to ask.",
)


def about_path(key: str) -> str:
    return "{}/about.html".format(key)


def _about_pages(graph: Graph, web: WebFacts) -> list:
    out = []
    for operator in web.operators:
        org = operator.org
        stream = _stream(graph, about_path(org.key))
        out.append(page(about_path(org.key), "About {}".format(org.name), (
            stream.pick(_OPERATOR_LEADS).format(org=org.name),
            "{} has been trading since {}.".format(org.name, fmt_date(operator.trading_since)),
            "Its operating permit number is {}.".format(operator.permit),
            stream.pick(_ABOUT_NOTES),
            stream.pick(_ABOUT_CLOSINGS),
        ), "fact"))
    for tariff in web.tariffs:
        org = tariff.org
        stream = _stream(graph, about_path(org.key))
        out.append(page(about_path(org.key), "About {}".format(org.name), (
            stream.pick(_OTHER_LEADS[org.kind]).format(org=org.name),
            stream.pick(_ABOUT_NOTES),
            "What we charge is on the prices page of this site.",
            stream.pick(_ABOUT_CLOSINGS),
        ), "fact"))
    return out


def prices_path(key: str) -> str:
    return "{}/prices.html".format(key)


def old_prices_path(key: str, year: int) -> str:
    return "{}/prices-{}.html".format(key, year)


def _price_pages(tariff: Tariff) -> list:
    org, current = tariff.org, tariff.prices[-1]
    kept = ("Earlier prices are kept on this site, on a page for each year in which one took effect."
            if tariff.kind == "revised" else "This page replaces every earlier price list.")
    out = [page(prices_path(org.key), "{}: prices".format(org.name), (
        "This page gives the current price of the {} charged by {}.".format(tariff.item, org.name),
        "The {} is {} per {}.".format(tariff.item, fmt_amount(current.cents), tariff.unit),
        "This price took effect on {}.".format(fmt_date(current.effective)),
        kept,
    ), "fact")]
    if tariff.kind == "revised":
        for price in tariff.prices[:-1]:
            year = price.effective.year
            out.append(page(old_prices_path(org.key, year), "{}: prices from {}".format(org.name, year), (
                "This page keeps an earlier price of the {} charged by {}, for the record.".format(
                    tariff.item, org.name),
                "From {}, the {} was {} per {}.".format(
                    fmt_date(price.effective), tariff.item, fmt_amount(price.cents), tariff.unit),
                "It has since been replaced. The current price is on the prices page of this site.",
            ), "fact"))
    return out


# --- the comparison site --------------------------------------------------------------------------

def feefinder_path(item: str) -> str:
    return "{}/{}.html".format(FEEFINDER, slug(item))


def shown_by_feefinder(tariff: Tariff):
    """The price the comparison site shows: the current one, or for a "disputed" tariff the one before."""
    return tariff.prices[-2] if tariff.kind == "disputed" else tariff.prices[-1]


def _feefinder_pages(graph: Graph, web: WebFacts) -> list:
    out = []
    for item in sorted({t.item for t in web.tariffs}):
        path = feefinder_path(item)
        stream = _stream(graph, path)
        entries = []
        for tariff in sorted((t for t in web.tariffs if t.item == item), key=lambda t: t.org.name):
            current = tariff.prices[-1]
            if tariff.kind == "disputed":
                # Checked while the older price still held: 17 to 76 days before the current one came.
                checked = current.effective - timedelta(days=17 + stream.below(60))
            else:
                # Checked since the current price came, and more than three days before the anchor.
                since = (graph.anchor - current.effective).days
                checked = current.effective + timedelta(days=1 + stream.below(min(20, since - 4)))
            entries.append("{}: {} per {}. Last checked on {}.".format(
                tariff.org.name, fmt_amount(shown_by_feefinder(tariff).cents), tariff.unit, fmt_date(checked)))
        out.append(page(path, "{}: {}".format(FEEFINDER_NAME, item), (
            "{} compares what organisations charge. This page lists the {} of each organisation we have "
            "checked.".format(FEEFINDER_NAME, item),
        ) + tuple(entries) + (
            "Prices change. We check each organisation from time to time and note the day beside its entry.",
        ), "fact"))
    return out


# --- the council's reports ------------------------------------------------------------------------

_WHO = ("The works crew", "A contractor", "The ward office", "The depot", "An inspector", "The night shift",
        "The survey team", "A resident", "The foreman", "The council engineer", "A volunteer group",
        "The planning desk")
_DID = ("reported", "noted", "found", "confirmed", "recorded", "observed", "explained", "agreed")
_WHAT = (
    "that the kerbs along the main street needed attention", "that several old signs had faded",
    "that water stood near the school gate after rain", "that the hedges by the crossing had grown over",
    "that the benches in the square wanted new slats", "that the depot gate stuck in cold weather",
    "that deliveries were best made early in the day", "that the lane behind the hall was too narrow for lorries",
    "that neighbours had asked for notice before noisy work", "that the paint on the railings was flaking",
    "that leaves blocked the grates every autumn", "that the footbridge boards were slippery when wet",
    "that the survey pegs had been moved by children at play", "that the old maps disagreed with the ground",
)
_WHEN = ("before the wet season", "after the spring fair", "during the school holidays", "once the frost had gone",
         "while the market was closed", "at the request of the ward meeting", "in time for the harvest parade",
         "as soon as the materials arrived", "over a long weekend", "with the help of the neighbouring ward")


def report_path(year: int) -> str:
    return "{}/works-report-{}.html".format(COUNCIL_SITE, year)


def _prose(stream: Stream) -> str:
    """A paragraph of the report that states no figure: sentences until it is long enough."""
    sentences: list = []
    while sum(map(len, sentences)) + len(sentences) < _FILLER_PARAGRAPH:
        sentences.append("{} {} {} {}.".format(
            stream.pick(_WHO), stream.pick(_DID), stream.pick(_WHAT), stream.pick(_WHEN)))
    return " ".join(sentences)


def summary_of(report: Report) -> tuple:
    """The paragraphs before the first chapter. They give what was budgeted, never what was spent."""
    out = ["This is the works report of {} for {}. It has a summary and a chapter for each of the {} "
           "wards.".format(COUNCIL, report.year, _NUMBER_WORDS[len(WARDS) - 1]),
           "Summary. The figures in this summary are budgets. What was spent is given ward by ward in the "
           "chapters that follow."]
    for index, category in enumerate(CATEGORIES):
        budgeted = sum(ward.lines[index].budgeted_cents for ward in report.wards)
        out.append("Across all wards, {} was budgeted for {} in {}.".format(
            fmt_amount(budgeted), category, report.year))
    return tuple(out)


def chapter_heading(number: int, ward: str) -> str:
    return "Chapter {}: {} ward.".format(_NUMBER_WORDS[number - 1], ward)


def _report_page(graph: Graph, report: Report) -> Page:
    path = report_path(report.year)
    stream = _stream(graph, path)
    paragraphs = list(summary_of(report))
    for number, ward in enumerate(report.wards, 1):
        paragraphs.append(chapter_heading(number, ward.name))
        for line in ward.lines:
            paragraphs.append("In {} ward, {} was budgeted for {} in {}, and {} was spent.".format(
                ward.name, fmt_amount(line.budgeted_cents), line.category, report.year,
                fmt_amount(line.spent_cents)))
            paragraphs.append(_prose(stream))
    return page(path, "{}: works report {}".format(COUNCIL, report.year), paragraphs, "long")


def fact_pages(graph: Graph, web: WebFacts) -> list:
    """Every page that states a fact of the web, and the about pages of the organisations with a tariff."""
    out = _landmark_pages(graph, web) + _about_pages(graph, web)
    for tariff in web.tariffs:
        out += _price_pages(tariff)
    out += _feefinder_pages(graph, web)
    out += [_report_page(graph, report) for report in web.reports]
    return out
