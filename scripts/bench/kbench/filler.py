"""The templates of the mail that carries no facts: personal threads and noise.

Data only; `mail` fills the `{slots}` from `SLOTS`, and `{org}` with the name of
the sending organisation. Mail in the likeness of the facts is in `shadow`.

The templates use the words of the signal mail (invoice, bill, booking, ticket,
receipt, payment, order, statement, due, total) so that no single keyword sets
the facts apart. None of them may say that the reader, or whoever writes to the
reader, booked, reserved, was invoiced or billed, or paid or owes anything, or
that the reader holds a ticket for travel; and none may hold a place of
`facts.PLACES`, a date, an amount or anything shaped like an identifier. The same
holds for the attachments. Personal
templates and their slots do not use "book" at all: the reader sends some of them.
"""
from __future__ import annotations


def _words(text: str) -> tuple:
    """The comma-separated values of one slot."""
    return tuple(" ".join(word.split()) for word in text.split(","))


SLOTS = {name: _words(values) for name, values in {
    # Noise.
    "topic": "slow cooking, winter gardens, local history, beginner crafts, night skies, house plants, board games,"
             " bird watching, sourdough, watercolours, tide pools, mending clothes, native bees, film photography,"
             " bicycle care, herbal teas",
    "event": "open day, members evening, swap meet, workshop, story hour, demonstration, tasting, guided tour,"
             " quiz night, repair morning, craft fair, film evening, plant sale, family afternoon",
    "goods": "gift sets, seasonal favourites, everyday basics, new arrivals, clearance items, starter kits,"
             " staff picks, refill packs, weekend bundles, classic ranges, sample boxes, workshop supplies",
    "percent": "5, 10, 15, 20, 25, 30, 35, 40",
    "change": "opening hours, privacy notice, membership terms, loyalty program, website, contact preferences,"
              " returns policy, accessibility guide, code of conduct, newsletter schedule, cookie settings,"
              " volunteer handbook",
    "season": "spring, summer, autumn, winter, the holidays, the new term, the long weekend, the rainy months,"
              " harvest time, the quiet season, the warmer weather, the cooler evenings",
    "period": "week, fortnight, month, season, quarter, term",
    "item": "seed catalogues, recipe cards, tote bags, sample postcards, pocket calendars, bookmarks,"
            " planting guides, pattern leaflets, programme booklets, sticker sheets, reading lists, care labels",
    "team": "front counter team, volunteers, workshop crew, newsletter editors, events committee, new apprentices,"
            " weekend staff, library corner, garden helpers, youth group",
    "project": "mural, seed library, repair shelf, oral history archive, rain garden, lending cupboard,"
               " recycling corner, window display, reading nook, bicycle stand, herb bed, photo wall",
    "count": "12, 18, 24, 31, 47, 56, 63, 78, 85, 92, 104, 137",
    "adjective": "cheerful, practical, curious, gentle, lively, hands-on, relaxed, surprising, friendly, thoughtful",
    # Personal.
    "dish": "mushroom risotto, fish pie, lentil soup, lamb stew, vegetable curry, apple crumble, leek tart,"
            " pumpkin soup, bean chilli, lemon cake, ginger biscuits, potato bake",
    "thing": "a salad, some bread, dessert, the good cheese, a bottle of something, biscuits, extra chairs,"
             " the big teapot, a fruit bowl, napkins, ice, the picnic rug",
    "day": "on Monday, on Tuesday, on Wednesday, on Thursday, on Friday, on Saturday, on Sunday, this weekend,"
           " next week, later on, one evening, after work",
    "outing": "picnic, garden party, beach walk, quiz night, choir concert, working bee, bush walk, street fair,"
              " bake sale, fishing trip, museum visit, dance class",
    "mishap": "runaway umbrella, collapsing chair, seagull incident, burnt sausages, muddy dog, flat tyre,"
              " missing corkscrew, sudden downpour, escaped balloon, soggy sandwiches, lost glove, noisy goose",
    "tool": "hedge trimmer, ladder, wheelbarrow, sewing machine, drill, pasta maker, jam pan, tent, trestle table,"
            " pressure sprayer, post-hole digger, label maker",
    "genre": "detective, science fiction, historical, adventure, comic, travel writing, gardening, poetry,"
             " mystery, biography, fantasy, nature",
    "chore": "fence, garage clear-out, compost heap, hall shelving, gutter clearing, shed roof, attic boxes,"
             " veggie beds, woodpile, curtain rails, path weeding, window washing",
    "plant": "lemon tree, fern, tomato seedling, succulent, rosemary, fig cutting, orchid, basil pot, passionfruit"
             " vine, lavender, chilli bush, mint patch",
    "club": "choir, garden club, reading circle, walking group, craft circle, film society, chess club, cycling group,"
            " history circle, bread bakers, sketching group, quiz team",
    "hobby": "knitting, pottery, chess, juggling, bread baking, sketching, ukulele, crosswords, beekeeping,"
             " origami, woodturning, stargazing",
    "relative": "my sister, my cousin, my neighbour, my uncle, my aunt, my brother, my flatmate, my old teacher,"
                " my nephew, my niece",
    "pet": "cat, dog, rabbit, budgie, goldfish, tortoise, guinea pig, canary, kitten, puppy",
}.items()}

# (subject, opening message, three answers in turn).
THREADS = (
    ("Dinner {day}: {dish}?",
     "Are you free for dinner? I was thinking of trying that {dish} recipe.",
     ("That sounds lovely. Shall I bring {thing}?",
      "Yes please, {thing} would be perfect.",
      "Done. See you then.")),
    ("Photos from the {outing} and the {mishap}",
     "I finally sorted the photos from the {outing}. Remind me to show you the funny ones.",
     ("Please do! I still laugh about the {mishap}.",
      "The {mishap} is in there, do not worry.",
      "Excellent. I will put the kettle on.")),
    ("Can I borrow your {tool} {day}?",
     "Could I borrow your {tool} for a few days? I want to get on with the {chore}.",
     ("Of course. It is in the shed, come by whenever suits.",
      "Thank you, I will look after it.",
      "No rush bringing it back.")),
    ("A novel for {relative}: {genre}?",
     "I have just finished a very good {genre} novel. Do you think {relative} would enjoy it?",
     ("I am sure of it. Could I read it first?",
      "I will drop it round with {thing}.",
      "You are too kind.")),
    ("Help with the {chore} {day}",
     "Any chance of a hand with the {chore}? Many hands and all that.",
     ("Happy to. I can manage a morning.",
      "Brilliant. I will make {dish} for lunch.",
      "In that case I will stay the afternoon too.")),
    ("How is the {plant} going since the {outing}?",
     "How is the {plant} I gave you? Mine is looking a bit sorry for itself.",
     ("Thriving, surprisingly. Try less water.",
      "I will. I may have been too keen.",
      "Bring it over if it gets worse.")),
    ("Setting up the hall for the {club} {outing}",
     "The hall needs setting up for the {club} {outing}. Could you help?",
     ("Count me in. What time of day?",
      "Early afternoon. Bring {thing} if you can.",
      "Will do.")),
    ("Raffle ticket ideas for the {club} {outing}",
     "We need a prize for the raffle at the {outing}. Any ideas before I print ticket stubs?",
     ("What about a hamper with {thing}?",
      "Good thinking. I will ask around the {club}.",
      "Put me down to help on the night.")),
    ("Running order for the {club} {outing}",
     "Here is my draft running order: welcome, {hobby} demonstration, then supper.",
     ("Could the supper come earlier? People get hungry.",
      "Fair point, I will swap the order.",
      "Perfect, thank you.")),
    ("{relative} is taking up {hobby}",
     "You will never guess: {relative} has taken up {hobby}. Any beginner tips?",
     ("Start small and do not buy all the gear at once.",
      "I will pass that on, though it may be too late.",
      "In that case, admire everything.")),
    ("Minding the {pet} {day}",
     "Could you look in on the {pet} while I am out? The food is by the door.",
     ("Gladly. Any strange habits I should know about?",
      "Only an interest in the {plant}. Keep them apart.",
      "Noted. We will get along.")),
    ("Recipe for {dish} with {thing}",
     "Would you send me your recipe for {dish}? I want to make it for the {club}.",
     ("Of course. The secret is to take your time.",
      "Any shortcuts?",
      "None that I will admit to.")),
    ("{hobby} lessons, {day}?",
     "I have been thinking about {hobby} lessons. Would you come along?",
     ("Why not. Is there a trial session?",
      "There is, and no payment is needed to try it.",
      "Then you have talked me into it.")),
    ("Lift to the {outing} {day}",
     "Do you want a lift to the {outing}? I have a spare seat.",
     ("Yes please. I will wait out the front.",
      "Lovely. I will bring the {tool} you asked about.",
      "You remembered. Thank you.")),
    ("Sorry about the {mishap} at the {outing}",
     "I still feel bad about the {mishap}. Let me make it up to you.",
     ("Nonsense, it was the best part of the day.",
      "I will bring you {dish} anyway.",
      "I will not say no to that.")),
    ("Cuttings from the {plant} for the {club}",
     "I have spare cuttings from the {plant}. Would the {club} like some?",
     ("They would love them. Bring them along.",
      "I counted {count} in total.",
      "That is more than enough to go round.")),
    ("Minutes of the {club} meeting about the {chore}",
     "I wrote up the minutes. The main decision was to tackle the {chore} together.",
     ("Thanks. Did we settle who brings the {tool}?",
      "I put your name next to it, I hope that is all right.",
      "It is, just this once.")),
    ("Returning your {tool} after the {chore}",
     "Your {tool} is clean and ready to come home. When suits you?",
     ("Leave it on the porch, whenever you pass.",
      "Will do, with {thing} by way of thanks.",
      "You know the way to my heart.")),
    ("Have you read the {genre} one the {club} chose?",
     "Are you reading along this time? I am halfway and not convinced.",
     ("Stick with it, the ending pays off.",
      "If you say so. I am due for a good ending.",
      "Tell me what you think when you get there.")),
    ("Gift idea for {relative}: {hobby}?",
     "I am stuck for a present for {relative}. Would something for {hobby} do?",
     ("Very much so. Keep the receipt in case of doubles.",
      "Wise. I will tuck it in the card.",
      "Let me know how it goes down.")),
    ("The {pet} and the {plant}",
     "A short report: the {pet} has discovered the {plant}.",
     ("Oh dear. Is there anything left of it?",
      "About half, and the culprit looks pleased.",
      "Move it up high and hope.")),
    ("{dish} for the {club} supper?",
     "It is my turn to cook for the {club}. Is {dish} too ambitious?",
     ("Not at all. Make double, they eat plenty.",
      "Then I will need to borrow {thing}.",
      "Come and collect it any time.")),
)

# Threads whose opening message has an attachment: (subject, opening message, three
# answers in turn). Half of them are forwarded, as one trap among the facts is.
ATTACHED_THREADS = (
    ("Fwd: Blank invoice for the {club}",
     "Passing this on: a blank invoice the {club} could use, attached. Have you seen it?",
     ("Not yet. Is it easy to fill in?",
      "Easier than the {chore}, I promise.",
      "Then I will show it to {relative}.")),
    ("Raffle ticket layout for the {club} {outing}",
     "The layout for the raffle ticket stubs is attached. Is the lettering too small?",
     ("A little. Could the {pet} go on it as well?",
      "I will try, next to the {plant}.",
      "Now it is perfect.")),
    ("Fwd: Bill of fare for the {outing}",
     "Passing this on: the bill of fare for the {outing}, attached. Have you seen it? They promise {dish}.",
     ("I have now. Who is bringing {thing}?",
      "You, I had hoped.",
      "Consider it done.")),
    ("Notes on {hobby} for {relative}",
     "I typed up my notes on {hobby}, attached. Would they suit {relative}?",
     ("Very well. I will hand them over {day}.",
      "Say that the first page matters most.",
      "I will read it aloud.")),
)
# The start of the file's name and its title, for each of those.
THREAD_PAPERS = (
    ("invoice-blank", "A blank invoice"), ("ticket-stub-layout", "Raffle ticket stubs"),
    ("bill-of-fare", "Bill of fare"), ("notes", "Notes for beginners"))

# What noise may have attached: (start of the file's name, title, how the body calls it).
PAPERS = (
    ("newsletter", "Newsletter", "the newsletter to print"),
    ("programme", "Programme", "the programme to print"),
    ("bill-of-fare", "Bill of fare", "the bill of fare of our kitchen"),
    ("ticket-raffle-rules", "Rules of the ticket raffle", "the rules of the ticket raffle"),
    ("invoice-template", "A blank invoice for clubs", "a blank invoice for clubs"),
    ("poster", "Poster", "a poster for your window"),
)

# Newsletters, offers, events, accounts, deliveries, surveys, community and policy: (subject, body).
NOISE = (
    # Newsletters.
    ("{org} newsletter: {topic} for {season}",
     "Hello,\n\nThis issue is all about {topic}. We also look back at our last {event}\n"
     "and share a few {goods} our team has been enjoying.\n\nWarm wishes,\n{org}\n"),
    ("What's new at {org}: {topic}",
     "Dear reader,\n\nOur next {event} has a theme of {topic}. Everyone is welcome,\n"
     "so bring a friend along for {season}.\n\n{org}\n"),
    ("Meet the {team} of {org}",
     "This {period} we introduce the {team}. Ask them about {topic};\nthey rarely stop once started.\n\n{org}\n"),
    ("{org} digest this {period}: the {project}",
     "Progress on the {project} has been {adjective}. In total, {count} people lent a hand.\n\n{org}\n"),
    ("Reading corner: {topic} and {goods}",
     "Our {team} suggest some {adjective} reading on {topic}, shelved beside the {goods}.\n\n{org}\n"),
    ("{org} guide: invoice templates for small clubs, {season} edition",
     "Treasurers, take heart. Our short guide compares invoice templates for small clubs,\n"
     "with a {adjective} aside on {topic}.\n\n{org}\n"),
    ("Top of the bill at the {org} {event}",
     "A {adjective} talk on {topic} is top of the bill at our next {event}.\n"
     "The rest of the bill will follow.\n\n{org}\n"),
    # Offers.
    ("{percent} percent off {goods} at {org}",
     "For a short time, take {percent} percent off our {goods}.\nAsk at the counter or look online.\n\n"
     "{org}\n\nTo stop these offers, reply with unsubscribe.\n"),
    ("{org}: {goods} are back for {season}",
     "You asked, we listened. Our {goods} have returned, with {percent} percent off\n"
     "for the first {period}.\n\n{org}\n"),
    ("A {adjective} offer on {goods} from {org}",
     "Members save {percent} percent on {goods} until the end of the {period}.\n"
     "We now accept contactless payment at the counter.\n\n{org}\n"),
    ("Last chance this {period}: {goods} from {org}",
     "Due to popular demand we have kept {goods} on the front table a little longer.\n\n{org}\n"),
    ("{org} is going paperless in time for {season}",
     "We will print a receipt only when asked. It saves paper for better things,\n"
     "such as our {project}.\n\n{org}\n"),
    # Events.
    ("An invitation to the {org} {event}",
     "You are invited to our {event}. Expect {topic}, friendly faces\n"
     "and {percent} percent off {goods} on the day.\nNo payment is needed to attend.\n\n{org}\n"),
    ("Ticket sales open for the {org} {event}",
     "Ticket sales open this {period} for our {event} on {topic}.\nNumbers are limited.\n\n{org}\n"),
    ("Booking opens next {period} for our {topic} {event}",
     "Booking opens next {period} for the {event}. It will be a {adjective} session\n"
     "run by the {team}.\n\n{org}\n"),
    ("Reminder: the {org} {event} is coming up",
     "Just a note that our {event} on {topic} is coming up soon.\nSpaces are limited.\n\n{org}\n"),
    ("Thank you for a {adjective} {event}",
     "The total number of visitors to the {event} was {count}. Thank you all.\n"
     "Next time we turn to {topic}.\n\n{org}\n"),
    ("{org} {event} moved indoors for {season}",
     "Due to the forecast, the {event} will be held inside. The {team} will point the way.\n\n{org}\n"),
    ("Entries invited: {org} {topic} contest",
     "Entries are due by the end of the {period}. The total number of entries last year\n"
     "was {count}, and we hope to beat it.\n\n{org}\n"),
    # Account notifications.
    ("Your {org} account: new {change}",
     "This is an automated notification.\n\nWe have updated our {change}. There is nothing you need to do.\n\n"
     "{org}\n"),
    ("{org} sign-in help, {season} update",
     "Signing in is now simpler. If you ever get stuck, the {team} can help.\n"
     "We will never ask for your password or payment details by email.\n\n{org}\n"),
    ("Your {org} preferences for {topic}",
     "You can now choose how often you hear about {topic} and {goods}.\nChange it at any time.\n\n{org}\n"),
    ("A short statement from the {org} {team}",
     "Our statement this {period}: the {project} is on track and morale is {adjective}.\n\n{org}\n"),
    # Deliveries.
    ("Your order of {item} is on its way from {org}",
     "Good news: your order of {item} is on its way. They are free, and we hope\n"
     "they brighten {season}.\n\n{org}\n"),
    ("Shipping update from {org}: {item}",
     "The free {item} have left our shelves. Allow about a {period} for the post.\n\n{org}\n"),
    ("{org}: a short delay with the {item}",
     "Due to a printing hiccup, the free {item} will post a little later than planned.\n\n{org}\n"),
    ("Now in the {org} foyer: free {item}",
     "Collect free {item} from the foyer, in no particular order of merit.\n"
     "The {team} restock them each {period}.\n\n{org}\n"),
    # Surveys.
    ("{org} survey: what did you think of the {event}?",
     "Two minutes is all it takes. Rank these in order of interest: {topic}, {goods},\n"
     "and the {project}.\n\n{org}\n"),
    ("Tell {org} your view on {topic}",
     "We are planning for {season} and would value your view on {topic}.\n"
     "We will acknowledge receipt of every reply.\n\n{org}\n"),
    ("Survey results: {topic} wins the {period}",
     "Of {count} replies in total, most asked for more on {topic}.\nThe {team} are on it.\n\n{org}\n"),
    # Community notices.
    ("{org} needs hands for the {project}",
     "Could you spare an hour for the {project}? The {team} supply tea.\n\n{org}\n"),
    ("Community notice: the {project} near {org}",
     "Work on the {project} starts this {period}. Please bear with the noise.\n\n{org}\n"),
    ("Lost property at {org} after the {event}",
     "A {adjective} assortment was left behind after the {event}. Describe yours to the {team}.\n\n{org}\n"),
    ("The {org} {project} fund: a {period} in review",
     "The total raised in spare buttons and goodwill is hard to measure.\n"
     "The count of helpers is easier: {count}.\n\n{org}\n"),
    # Policy updates.
    ("{org} has updated its {change}",
     "We have revised our {change} ahead of {season}. The new text is on our website.\n\n{org}\n"),
    ("A statement on the {org} {change}",
     "We have published a statement on our {change} and privacy practice.\n"
     "The {team} welcome questions.\n\n{org}\n"),
    ("Policy note for {season}: {change} at {org}",
     "A small change to our {change} takes effect next {period}.\n"
     "Each receipt and order form now carries a link to it.\n\n{org}\n"),
    ("How {org} handles a bill from a supplier: our {change}",
     "In the interest of openness, our {change} now explains how a supplier bill\n"
     "is checked, and how the {team} record each invoice.\n\n{org}\n"),
)
