"""The pages of a world's web that state no fact, and the whole web in one list.

Three kinds, so that no cheap search sets the pages with facts apart:

- a **shadow** of every page that states a fact: on the same site, under `guide/`, quoting that page
  with every value left out (`shadow.redact`). Whatever word or phrase finds the page finds its shadow;
- **filler**: the pages a real site has around its facts (contact, opening hours, news), eight
  organisations with nothing to ask about, places without a landmark, and a news site whose posts name
  the organisations and places of the facts without a value;
- an **index** per site, which names every page of the site and gives its address as text.

No page written here states a permit number, an amount or a date of the facts. Names of
organisations and places stay: a page is about them, and no web key holds one.
"""
from __future__ import annotations

from . import facts, shadow, web, webfacts
from .facts import PLACES, Graph
from .web import Page, page
from .webfacts import COUNCIL, PERMIT_SHAPE, WebFacts

HERALD, HERALD_NAME = "herald", "The Regional Herald"
_NOISE_SITES = 8
_POSTS = 40
_OTHER_PLACES = 16

# Says, in the shadow's own words, that what follows states nothing. A reader must be able to tell the
# sample from a page that counts; it is also what a search hit shows of a shadow.
_GUIDE_LEAD = ("This is a layout guide: a sample of how a page of this kind is set out. The figures and "
               "reference numbers in the sample are left out and its dates are changed, so it states "
               "nothing about anyone.")
_GUIDE_TITLE = "{}: layout guide"


def shadow_path(path: str) -> str:
    site, _, name = path.rpartition("/")
    return "{}/guide/{}".format(site, name)


def shadow_of(found: Page, taken: frozenset) -> Page:
    """The page's shadow: its paragraphs with every value left out. A long document's quotes its summary."""
    quoted = found.paragraphs
    if found.role == "long":
        chapters = [i for i, paragraph in enumerate(quoted) if paragraph.startswith("Chapter ")]
        quoted = quoted[:chapters[0]] if chapters else quoted
    return page(shadow_path(found.path), _GUIDE_TITLE.format(found.title),
                (_GUIDE_LEAD,) + tuple(shadow.redact(p, taken, places=False, shapes=(PERMIT_SHAPE,))
                                       for p in quoted),
                "shadow")


# What an organisation's site has beside its facts: file name -> (title, variants of its paragraphs).
# "permit", "prices", "trading" and "opened" are words of the facts, so filler uses them too.
_SITE_PAGES = {
    "contact.html": ("Contact {org}", (
        ("To reach {org}, write to the office or call at the counter during opening hours.",
         "Letters are answered within the week. Please give your name and say what the matter is about.",
         "Questions about prices, a permit or a booking are passed to the member of staff who knows most."),
        ("{org} can be reached by letter, by telephone and at the counter.",
         "Please say whether your question is about prices, about opening hours or about something else.",
         "We do not answer questions about other organisations; their own sites say how to reach them."),
    )),
    "opening-hours.html": ("{org}: opening hours", (
        ("The counter of {org} is open on weekdays from nine in the morning until five in the afternoon.",
         "On Saturdays it is open until noon. It is closed on Sundays and on public holidays.",
         "The hours have not changed since the office opened, and no change is planned."),
        ("{org} keeps the same opening hours all year: weekdays from nine until five.",
         "The counter closes for lunch between half past twelve and one.",
         "Since trading on Saturdays began, the counter has also opened on Saturday mornings."),
    )),
    "news.html": ("{org}: news", (
        ("News from {org}: the office has been repainted and the notice board has moved to the entrance.",
         "A new leaflet explains how our prices are set and when they are reviewed. It quotes no price.",
         "Our operating paperwork was renewed without remark, as it is every year."),
        ("News from {org}: two new members of staff have joined the team this season.",
         "The open day was well attended. Many visitors asked how long we have been trading.",
         "A reminder: nobody from {org} will ever ask for a permit number or a payment at your door."),
    )),
}
_NOISE_ABOUT = (
    ("{org} is a small local business, and this page says who we are.",
     "We opened long ago and have been part of the neighbourhood ever since.",
     "We hold no operating permit, because our line of business needs none.",
     "The other pages of this site say how to reach us and what is new."),
    ("This page introduces {org} to visitors who do not know us yet.",
     "We are run by a family and a handful of helpers, and we have been trading for many years.",
     "Our prices are on the board in the shop; this site does not list them.",
     "For anything this page does not answer, our contact page says how to ask."),
)
_POST_TITLES = ("{org} at the regional open day", "A visit to {place}", "{org} and the long winter",
                "Letters: on travelling to {place}", "{org}: a reader writes", "Notes from {place}")
_POST_PARAGRAPHS = (
    "Our reporter spent a morning with {org} and came back with a notebook full of small stories.",
    "The road to {place} was quiet, and the old signpost at the junction has been straightened at last.",
    "Readers ask whether {org} will change its prices. The office would not be drawn on a figure.",
    "At {place} the talk was of the weather, of the fair, and of how long the landmark has stood there.",
    "A spokesperson for {org} said that its paperwork was in order and that it had nothing to add.",
    "Nobody at {place} could say on which day the building opened, though everyone had a guess.",
    "The council's works report was mentioned too; what was budgeted and what was spent is for another day.",
    "{org} has been trading for longer than most readers can remember, the meeting was told.",
    "The visitors' book at {place} is full of kind remarks, and a new one has been ordered.",
    "We will return to {org} in a later edition, when there is more to tell.",
)
_PLACE_PARAGRAPHS = (
    ("{place} has an entry in this gazetteer although no transport landmark is recorded there.",
     "Travellers pass through {place} on the way to other places, and the road is well kept.",
     "If a landmark is opened at {place}, this entry will say who operates it."),
    ("This gazetteer entry is for {place}, where no transport landmark has been recorded.",
     "The nearest landmarks have entries of their own in this gazetteer.",
     "Readers who know of a landmark at {place} are asked to write to the editors."),
)
# Site -> (file name, title, paragraphs) for the three sites that belong to no organisation.
_OWN_PAGES = {
    web.COUNCIL_SITE: (
        ("about.html", "About " + COUNCIL,
         (COUNCIL + " looks after the roads, paths and public places of its twelve wards.",
          "Each year it publishes a works report, which says what was budgeted and what was spent in each ward.",
          "The reports are long. Each has a summary and a chapter for every ward.")),
        ("contact.html", "Contact " + COUNCIL,
         ("Write to " + COUNCIL + " at the shire hall, or speak to your ward office.",
          "Questions about a works report are answered by the works department.",
          "Please name the ward and the kind of work your question is about.")),
        ("meetings.html", COUNCIL + ": meetings",
         ("The council meets in the shire hall, and its meetings are open to everyone.",
          "Ward meetings are held in each ward and are announced on the notice boards.",
          "Minutes are kept at the shire hall and may be read there during opening hours.")),
    ),
    web.FEEFINDER: (
        ("about.html", "About " + web.FEEFINDER_NAME,
         (web.FEEFINDER_NAME + " compares what organisations charge for the same thing.",
          "We check an organisation's price from time to time and note the day beside it.",
          "A price may have changed since we last checked it. The organisation's own site is the one to trust.")),
        ("method.html", web.FEEFINDER_NAME + ": how we check",
         ("This page explains how " + web.FEEFINDER_NAME + " collects the prices it shows.",
          "A volunteer reads the organisation's own price page and copies the price by hand.",
          "Each entry says when it was last checked. An entry checked long ago may be out of date.")),
    ),
}


def _site_names(graph: Graph, web_facts: WebFacts) -> dict:
    """Site -> the name its index is titled with, for every site of the world."""
    names = {web.GAZETTEER: web.GAZETTEER_NAME, web.FEEFINDER: web.FEEFINDER_NAME,
             web.COUNCIL_SITE: COUNCIL, HERALD: HERALD_NAME}
    for org in _fact_orgs(web_facts) + _noise_orgs(graph):
        names[org.key] = org.name
    return names


def _fact_orgs(web_facts: WebFacts) -> list:
    return [o.org for o in web_facts.operators] + [t.org for t in web_facts.tariffs]


def _noise_orgs(graph: Graph) -> list:
    return [o for o in graph.orgs if o.kind == "noise"][:_NOISE_SITES]


def filler_pages(graph: Graph, web_facts: WebFacts) -> list:
    """Every page that neither states a fact nor shadows one, but for the indexes (`render` adds them)."""
    out = []
    for org in _fact_orgs(web_facts) + _noise_orgs(graph):
        for name, (title, variants) in _SITE_PAGES.items():
            path = "{}/{}".format(org.key, name)
            chosen = web._stream(graph, path).pick(variants)
            out.append(page(path, title.format(org=org.name), [p.format(org=org.name) for p in chosen], "filler"))
    for org in _noise_orgs(graph):
        path = web.about_path(org.key)
        chosen = web._stream(graph, path).pick(_NOISE_ABOUT)
        out.append(page(path, "About {}".format(org.name), [p.format(org=org.name) for p in chosen], "filler"))

    with_landmark = {m.place for m in web_facts.landmarks}
    others = web._stream(graph, web.GAZETTEER).shuffle([p for p in PLACES if p not in with_landmark])
    for place in others[:_OTHER_PLACES]:
        path = web.landmark_path(place)
        chosen = web._stream(graph, path).pick(_PLACE_PARAGRAPHS)
        out.append(page(path, place, [p.format(place=place) for p in chosen], "filler"))

    orgs, places = _fact_orgs(web_facts), [m.place for m in web_facts.landmarks]
    for number in range(1, _POSTS + 1):
        path = "{}/post-{:02d}.html".format(HERALD, number)
        stream = web._stream(graph, path)
        org, place = stream.pick(orgs).name, stream.pick(places)
        paragraphs = [p.format(org=org, place=place) for p in stream.shuffle(_POST_PARAGRAPHS)[:4]]
        out.append(page(path, stream.pick(_POST_TITLES).format(org=org, place=place), paragraphs, "filler"))

    for site, pages in _OWN_PAGES.items():
        out += [page("{}/{}".format(site, name), title, paragraphs, "filler") for name, title, paragraphs in pages]
    return out


def _index(site: str, name: str, pages: list) -> Page:
    lines = ["{}: {}".format(found.title, web.address(found.path)) for found in pages]
    return page("{}/index.html".format(site), "{}: site index".format(name),
                ["This is the index of the site of {}. Each paragraph below names one page and gives its "
                 "address.".format(name)] + lines, "filler")


def taken_dates(graph: Graph, web_facts: WebFacts) -> frozenset:
    """Every day a key of the world could hold: no page without facts states one."""
    return facts.fact_dates(graph) | webfacts.fact_dates(web_facts)


def render(graph: Graph, web_facts: WebFacts) -> list:
    """The whole web of a world, sorted by path: fact pages, a shadow of each, filler, an index per site."""
    stating = web.fact_pages(graph, web_facts)
    taken = taken_dates(graph, web_facts)
    pages = stating + [shadow_of(found, taken) for found in stating] + filler_pages(graph, web_facts)
    for site, name in sorted(_site_names(graph, web_facts).items()):
        pages.append(_index(site, name, sorted((p for p in pages if p.site == site), key=lambda p: p.path)))
    pages.sort(key=lambda p: p.path)
    paths = [p.path for p in pages]
    if len(set(paths)) != len(paths):
        raise RuntimeError("two pages of the web have one path: {}".format(
            sorted(path for path in set(paths) if paths.count(path) > 1)))
    return pages
