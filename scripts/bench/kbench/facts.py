"""The fact graph: everything that is true in one generated world.

People, organisations, invoices, bills and bookings, with the deliberate traps
among them. Mail is rendered from this graph and questions and answer keys are
derived from it, so the two cannot disagree.

Every date is drawn as a number of days relative to the anchor, so moving the
anchor moves every date and changes nothing else. All choice goes through
`rng.Stream`, one stream per kind of fact and attempt.
"""
from __future__ import annotations

from dataclasses import dataclass
from datetime import date, datetime, timedelta, timezone
from typing import Optional

from .rng import Stream

# All names are invented.
PEOPLE = tuple("""
Ada Pellworth,Basil Quennell,Cora Vantreight,Dorian Ashcombe,Edda Marrowby,Felix Trundle,Greta Holloway,
Hugo Fennimore,Ines Calloway,Jasper Winterby,Kira Sandoval,Leon Brackwater,Mabel Thorncroft,Nils Averling,
Opal Ferrier,Piet Lanscombe,Quilla Dunmore,Rosa Tennick,Silas Moorcroft,Tamsin Oakhurst,Ulric Penhale,
Vera Stallard,Wim Harrowgate,Xenia Colvard,Yusuf Belcastle,Zelda Inchbald,Anton Meriwether,Britta Saltash,
Casper Lindqvist,Delia Ravensworth,Emil Kettering,Flora Ombersley,Gideon Pryor,Hattie Vellacott,Ivo Strandberg,
Juno Larkspur,Kasimir Doyle,Linnea Stoneleigh,Matteo Silverlock,Nadia Ferncastle,Oskar Wendlebury,Petra Coldwell,
Rupert Amberley,Sunniva Blackett,Teodor Mansbridge,Una Whitlow,Viggo Elderfield,Wanda Ostrowe
""".replace("\n", "").split(","))

# The first word of each organisation name is unique: it becomes the org's key.
UTILITY_NAMES = tuple("""
Brightwell Power,Clearbrook Water,Emberline Gas,Fibrelane Internet,Stormgate Electricity,Ridgeflow Waterworks,
Hearthstone Heating,Signalmoor Telecom
""".replace("\n", "").split(","))

TRADE_NAMES = tuple("""
Alderwick Plumbing,Bramblecote Joinery,Cindervale Electrical,Dovetail Carpentry,Elmsworth Roofing,
Foxglove Landscaping,Gritstone Masonry,Hollybank Painting,Ironbark Fencing,Juniper Glazing,Kestrel Tiling,
Larchfield Flooring,Mossgate Gutters,Nettlebed Paving,Oakenshaw Cabinets,Pebblecrest Drainage,
Quarrymead Concrete,Rowanhurst Solar
""".replace("\n", "").split(","))

TRANSPORT_NAMES = tuple("""
Skylark Airways,Tidewater Ferries,Vantage Rail,Wayfarer Coaches,Zephyr Airlines,Northbound Express,
Causeway Shuttles
""".replace("\n", "").split(","))

NOISE_NAMES = tuple("""
Amberleaf Books,Bluefinch Garden Centre,Copperkettle Cafe,Driftwood Outfitters,Evergreen Pharmacy,
Fernhollow Nursery,Gallowglass Games,Honeycomb Bakery,Inkwell Stationers,Jollyboat Sailing Club,
Kindling Cookware,Lanternfish Aquarium,Marigold Florist,Nightjar Records,Orchardside Market,Paperboat Theatre,
Quiverwood Archery,Riverbend Library,Saffron Kitchen,Thistledown Textiles,Umberfield Museum,Velvetmoss Spa,
Windlass Hardware,Yarrow Yoga,Ashgrove Cycles,Birchall Optics,Cobblestone Cinema,Dunlin Birdwatchers,
Elderberry Preserves,Falconer Fitness,Glasshouse Gallery,Heronry Gazette,Ivybridge Pets,Jackdaw Antiques,
Kettlewell Brewery,Limekiln Pottery
""".replace("\n", "").split(","))

PLACES = tuple("""
Port Ellery,Marrowgate,Saint Ivel,Carrick Vale,Dunmorrow,Eastmarch,Fallowfield,Glenharbour,Highcairn,
Isle of Wenn,Jarrowmere,Kingsreach,Lowenford,Mistral Bay,Norrington,Ottermouth,Pinecrest,Queensferry Point,
Ravensholm,Silverstrand,Thornby,Upper Ashby,Verrin Falls,Westerlund,Yarnfield,Zennor Cross,Alderney Heights,
Brackenridge,Coldharbour,Deepwater,Elmstead,Foxton Lea,Gullhaven,Hollowmere,Ironcliff,Cinnabar Flats,
Kelpie Sound,Larkhill,Moorhaven,Nettleford,Oxenholt,Pennyquay,Redmarsh,Sableford,Tarnwick,Wrenfield,
Amberly Downs,Bellwater
""".replace("\n", "").split(","))

ITEMS = tuple("""
Call-out fee,Labour on site,Travel to site,Copper pipe,Timber framing,Roof flashing,Exterior paint,
Interior paint,Floor tiles,Grout and adhesive,Safety barriers,Scaffold hire,Skip bin hire,Waste removal,
Cable and conduit,Circuit breakers,Light fittings,Tap fittings,Drain inspection,Gutter guard,Fence posts,
Treated palings,Gravel delivery,Concrete mix,Window glass,Door hardware,Cabinet hinges,Benchtop offcut,
Sealant and fillers,Surface preparation,Pressure cleaning,Site survey,Design drawings,Council paperwork,
Equipment hire,Fasteners and brackets,Insulation batts,Plasterboard sheets,Weatherproofing,Final clean
""".replace("\n", "").split(","))

# The forms of the two kinds of identifier, as `_code` reads them: "A" is a capital, "9" a digit. An
# answer key carries them too, so that an identifier nobody ever wrote is known for one.
INVOICE_SHAPE = "AA-99999"
BOOKING_SHAPE = "AA9-AAA"

_DOMAINS = ("example.com", "example.org", "example.net")
_LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
_DIGITS = "0123456789"
# No date lies this close to the anchor, on either side.
_WINDOW = 3


@dataclass(frozen=True)
class Person:
    name: str
    email: str


@dataclass(frozen=True)
class Org:
    key: str
    name: str
    email: str
    kind: str  # "utility" | "trade" | "transport" | "noise"


@dataclass(frozen=True)
class Line:
    desc: str
    cents: int


@dataclass(frozen=True)
class Invoice:
    number: str
    org: Org  # the sender if received, the customer if sent
    direction: str  # "received" | "sent"
    issued: date
    due: date
    lines: tuple[Line, ...]
    total_cents: int
    customer_no: int
    paid_on: Optional[date]
    reminder_on: Optional[date]
    forwarded_by: tuple[Person, ...]


@dataclass(frozen=True)
class Bill:
    org: Org
    issued: date
    amount_cents: int
    has_pdf: bool


@dataclass(frozen=True)
class Leg:
    origin: str
    dest: str
    depart: datetime


@dataclass(frozen=True)
class Booking:
    ref: str
    org: Org
    booked_on: date
    legs: tuple[Leg, ...]
    copies: int
    reminders: tuple[date, ...]
    resent_with: Optional[str]  # an invoice number

    @property
    def starts(self) -> date:
        """The day its first leg departs."""
        return self.legs[0].depart.date()


@dataclass(frozen=True)
class Graph:
    seed: int
    anchor: date
    attempt: int
    me: Person
    contacts: tuple[Person, ...]
    orgs: tuple[Org, ...]
    invoices: tuple[Invoice, ...]
    bills: tuple[Bill, ...]
    bookings: tuple[Booking, ...]
    never_visited: str


class CannotBuild(Exception):
    """There is no such world: the mail size is too small, or the facts leave nothing to choose from."""


def _draw(make, ok, what: str):
    """The first value from `make` that `ok` accepts, within 1 000 draws."""
    for _ in range(1000):
        value = make()
        if ok(value):
            return value
    raise RuntimeError("1000 draws gave no " + what)


def _clear(offset: int) -> bool:
    """Whether a day this many days from the anchor is outside the window."""
    return abs(offset) > _WINDOW


def _between(stream: Stream, lo: int, hi: int) -> int:
    """A uniform value in lo..hi, both ends included."""
    return lo + stream.below(hi - lo + 1)


def _code(stream: Stream, shape: str) -> str:
    """A string of the shape: "A" is a capital, "9" a digit, anything else itself."""
    pools = {"A": _LETTERS, "9": _DIGITS}
    return "".join(stream.pick(pools[c]) if c in pools else c for c in shape)


def _person(stream: Stream, name: str) -> Person:
    return Person(name, "{}@{}".format(name.lower().replace(" ", "."), stream.pick(_DOMAINS)))


def _orgs(stream: Stream) -> list:
    out = []
    # 4 utilities; 5 suppliers then 4 customers, all "trade"; 3 carriers; 30 noise senders.
    for names, count, kind, mailbox in (
        (UTILITY_NAMES, 4, "utility", "billing"),
        (TRADE_NAMES, 9, "trade", "accounts"),
        (TRANSPORT_NAMES, 3, "transport", "bookings"),
        (NOISE_NAMES, 30, "noise", "news"),
    ):
        for name in stream.shuffle(names)[:count]:
            key = name.split()[0].lower()
            email = "{}@{}.{}".format(mailbox, key, stream.pick(_DOMAINS))
            out.append(Org(key, name, email, kind))
    return out


def _lines(stream: Stream) -> tuple:
    descs = stream.shuffle(ITEMS)[: _between(stream, 6, 14)]
    return tuple(Line(desc, stream.cents(500, 90000)) for desc in descs)


def _invoices(stream: Stream, anchor: date, orgs: list, contacts: tuple) -> list:
    trade = [o for o in orgs if o.kind == "trade"]
    suppliers, customers = trade[:5], trade[5:]
    # Every supplier sends at least two, so "another invoice from the same one" always exists.
    senders = stream.shuffle(suppliers * 2 + [stream.pick(suppliers) for _ in range(4)])
    recipients = [stream.pick(customers) for _ in range(4)]
    customer_nos = {org: _between(stream, 10000, 99999) for org in trade}

    numbers: list = []
    drafts = []  # (number, org, direction, issued offset, due offset, lines)
    for org, direction in [(o, "received") for o in senders] + [(o, "sent") for o in recipients]:
        number = _draw(lambda: _code(stream, INVOICE_SHAPE), lambda n: n not in numbers, "unused invoice number")
        numbers.append(number)
        issued, term = _draw(
            lambda: (-_between(stream, 10, 330), stream.pick((14, 21, 30))),
            lambda pair: _clear(pair[0] + pair[1]),
            "due date away from the anchor",
        )
        lines = _draw(lambda: _lines(stream),
                      lambda ls: sum(x.cents for x in ls) % 100 != 0,
                      "invoice total with cents")
        drafts.append((number, org, direction, issued, issued + term, lines))

    # The traps, as indices into the received drafts (the first 14).
    received = list(range(len(senders)))
    # A reminder follows the due date and a payment follows the reminder, all 4 or more days ago.
    long_due = [i for i in received if drafts[i][4] <= -6]
    if not long_due:
        raise CannotBuild("no invoice was due long enough ago for a reminder and a payment since; take another seed")
    reminded = stream.pick(long_due)
    rest = stream.shuffle([i for i in received if i != reminded])
    paid, forwarded = rest[:3], rest[3]

    paid_on: dict = {}
    reminder_on: dict = {}
    due = drafts[reminded][4]
    reminder_on[reminded] = due + _between(stream, 1, min(7, -5 - due))
    paid_on[reminded] = reminder_on[reminded] + _between(stream, 1, min(10, -4 - reminder_on[reminded]))
    for i in paid:
        issued = drafts[i][3]
        paid_on[i] = issued + _between(stream, 3, min(28, -4 - issued))
    forwarders = tuple(stream.shuffle(contacts)[:2])

    def day(offset):
        return None if offset is None else anchor + timedelta(days=offset)

    out = [
        Invoice(number, org, direction, day(issued), day(due), lines,
                sum(x.cents for x in lines), customer_nos[org],
                day(paid_on.get(i)), day(reminder_on.get(i)),
                forwarders if i == forwarded else ())
        for i, (number, org, direction, issued, due, lines) in enumerate(drafts)
    ]
    return sorted(out, key=lambda inv: (inv.issued, inv.number))


def _bills(stream: Stream, anchor: date, orgs: list) -> list:
    out = []
    for index, org in enumerate(o for o in orgs if o.kind == "utility"):
        newest = -_between(stream, 5, 40)
        # 31 days apart, so no two bills of one utility fall in the same calendar month.
        for back in range(17, -1, -1):
            out.append(Bill(org, anchor + timedelta(days=newest - 31 * back),
                            stream.cents(3000, 40000),
                            has_pdf=not (index == 0 and back == 0)))
    return out


def _bookings(stream: Stream, anchor: date, orgs: list, invoices: list) -> list:
    carriers = [o for o in orgs if o.kind == "transport"]
    # The invoice that carries the resent tickets is not the forwarded one.
    candidates = [i for i in invoices if i.direction == "received" and not i.forwarded_by]
    latest = max((i.issued - anchor).days for i in candidates)

    def nine_days():
        days: list = []
        while len(days) < 9:
            days.append(_draw(lambda: -_between(stream, 6, 400), lambda d: d not in days, "free booking day"))
        return sorted(days)

    # Some received invoice must be newer than the fifth-newest booking.
    booked = _draw(nine_days, lambda days: days[-5] < latest, "booking days older than an invoice")

    reminded, resent = stream.shuffle(range(4))[:2]  # two of the four oldest
    multi = stream.shuffle(range(9))[:3]
    tripled = stream.pick([i for i in range(9) if i not in (reminded, resent)])

    carrier = stream.pick([i for i in candidates if (i.issued - anchor).days > booked[-5]])

    # Both reminders are later than every booking; the newest is at -6 or earlier, so two days exist.
    free = list(range(booked[-1] + 1, -_WINDOW))
    reminders = tuple(anchor + timedelta(days=d) for d in sorted(stream.shuffle(free)[:2]))

    home = stream.pick(PLACES)
    away = [p for p in PLACES if p != home]

    refs: list = []
    out = []
    for i, offset in enumerate(booked):
        ref = _draw(lambda: _code(stream, BOOKING_SHAPE), lambda r: r not in refs, "unused booking reference")
        refs.append(ref)
        count = _between(stream, 2, 3) if i in multi else 1
        stops = [home] + stream.shuffle(away)[:count]
        possible = [offset + d for d in range(5, 61) if _clear(offset + d)]
        departs = sorted(stream.shuffle(possible)[:count])
        legs = tuple(
            Leg(origin, dest,
                datetime.combine(anchor + timedelta(days=d), datetime.min.time(), timezone.utc)
                + timedelta(hours=_between(stream, 6, 20), minutes=5 * stream.below(12)))
            for origin, dest, d in zip(stops, stops[1:], departs))
        out.append(Booking(ref, stream.pick(carriers), anchor + timedelta(days=offset), legs,
                           copies=3 if i == tripled else 1,
                           reminders=reminders if i == reminded else (),
                           resent_with=carrier.number if i == resent else None))
    return out


def fact_dates(graph: Graph) -> frozenset:
    """Every day the facts name, and the days within the window about the anchor.

    Filler that states a full date takes one that is not among these, so that no date in filler is a
    value of a key or reads as "this week".
    """
    days = [graph.anchor + timedelta(days=offset) for offset in range(-_WINDOW, _WINDOW + 1)]
    for inv in graph.invoices:
        days += [inv.issued, inv.due, inv.paid_on, inv.reminder_on]
    days += [bill.issued for bill in graph.bills]
    for booking in graph.bookings:
        days += [booking.booked_on] + list(booking.reminders) + [leg.depart.date() for leg in booking.legs]
    return frozenset(day for day in days if day is not None)


def build_graph(seed: int, anchor: date, attempt: int = 0) -> Graph:
    """The graph for (seed, anchor, attempt). A higher attempt gives a different one."""
    def stream(kind: str) -> Stream:
        return Stream(seed, "{}#{}".format(kind, attempt))

    people = stream("people")
    me, *contacts = [_person(people, name) for name in people.shuffle(PEOPLE)[:9]]
    orgs = _orgs(stream("orgs"))
    invoices = _invoices(stream("invoices"), anchor, orgs, tuple(contacts))
    bills = _bills(stream("bills"), anchor, orgs)
    bookings = _bookings(stream("bookings"), anchor, orgs, invoices)
    visited = {p for b in bookings for leg in b.legs for p in (leg.origin, leg.dest)}
    never_visited = stream("never_visited").pick([p for p in PLACES if p not in visited])
    return Graph(seed, anchor, attempt, me, tuple(contacts), tuple(orgs), tuple(invoices),
                 tuple(bills), tuple(bookings), never_visited)
