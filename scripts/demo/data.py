#!/usr/bin/env python3
"""A made-up person's Task, one action per line, for a test node only.

A full inbox, a busy week (overlapping, repeating, all-day and multi-day
events, one past midnight), 300 to-dos with subtasks, dates and long names,
six projects, three weeks of timers and one running. Everything is around
today, so it looks the same whenever it is made.

    scripts/demo/data.py | TASK_NODE=ws://127.0.0.1:18321/sync \\
        cargo run -p task --no-default-features --example replay
"""

import datetime as dt
import json
import random
import sys
import zoneinfo

ZONE = "America/Los_Angeles"
zone = zoneinfo.ZoneInfo(ZONE)
now = dt.datetime.now(zone).replace(microsecond=0)
today = now.date()
monday = today - dt.timedelta(days=today.weekday())
rng = random.Random(7)
ME = {"key": "user:demo", "name": "Robin"}
BOT = {"key": "bot:helper", "name": "Helper"}


def send(to, do, **more):
    print(json.dumps({"to": to, "do": do, **more}))


def day(offset):
    return today + dt.timedelta(days=offset)


def at(date, hour, minute=0):
    return dt.datetime.combine(date, dt.time(hour % 24, minute), zone) + dt.timedelta(days=hour // 24)


def instant(moment):
    return int(moment.timestamp())


def zoned(moment):
    return {"instant": instant(moment), "zone": ZONE, "offset": int(moment.utcoffset().total_seconds())}


# --- projects -------------------------------------------------------------

PROJECTS = [
    ("kitchen", "Kitchen renovation", "home", "active", -40, 35),
    ("spring-concert", "Spring concert", "event", "active", -20, 80),
    ("garden", "Garden and greenhouse", "home", "active", -90, None),
    ("newsletter", "Neighbourhood newsletter, the winter double issue", "work", "active", -10, 12),
    ("taxes", "Taxes 2026", "admin", "on_hold", -5, 104),
    ("bike-trip", "Coast bike trip", "travel", "done", -150, -60),
]
for id, name, kind, state, start, target in PROJECTS:
    send("project", {"action": "create", "id": id, "name": name, "kind": kind, "created": instant(at(day(start), 9))}, by="task")
    send(
        "project",
        {"action": "set_dates", "id": id, "start": str(day(start)), "target": str(day(target)) if target is not None else None},
        by="task",
    )
    if state != "active":
        send("project", {"action": "set_state", "id": id, "state": state}, by="task")

# --- to-dos ---------------------------------------------------------------

LONG = (
    "Write to the council about the permit for the street party in June, attach last year's letter, the insurance "
    "certificate and the map with the two closed junctions, and ask whether the deposit is still 150"
)
VERBS = ["Order", "Call", "Fix", "Clean", "Book", "Send", "Check", "Return", "Plan", "Sort", "Print", "Measure", "Sharpen", "Water"]
THINGS = [
    "the tile samples", "the plumber", "the back door", "the gutters", "the rehearsal room", "the invoices", "the boiler pressure",
    "the library books", "the seating plan", "the seed boxes", "the programme", "the worktop", "the kitchen knives", "the seedlings",
    "the smoke alarms", "the choir folders", "the car insurance", "the winter tyres", "the photo prints", "the spare keys",
]
TAGS = ["home", "phone", "errand", "music", "admin", "garden", "gear"]
CONTEXTS = ["@home", "@desk", "@phone", "@town"]
PEOPLE = ["Ana Lindqvist", "Marek", "Mrs Oduya", "the landlord", "Jo from the print shop"]


def todo(id, title, created=-7, **fields):
    value = {"id": id, "title": title, "creator": ME, "created": instant(at(day(created), 10)), **fields}
    send("todo", {"action": "add", "todo": value})


def placed(date, hour, minute, minutes):
    return {"start": zoned(at(date, hour, minute)), "length": minutes * 60}


todo("t-permit", LONG, priority="high", due=str(day(0)), tags=["admin"], contexts=["@desk"], project="newsletter", estimate=5400,
     notes="Last year's letter is in the shared folder.\n\n- insurance certificate\n- map with the closed junctions\n- ask about the deposit")
todo("t-drummer", "Call the drummer about Saturday", due=str(day(0)), priority="critical", tags=["phone", "music"], project="spring-concert", estimate=900)
todo("t-tiles", "Choose the tiles", due=str(day(2)), priority="high", project="kitchen", estimate=3600, placed=placed(day(0), 16, 0, 60))
for n, (title, done) in enumerate([("Measure the wall behind the cooker", True), ("Order three samples", True), ("Ask Ana which green she meant", False),
                                   ("Compare the two quotes", False), ("Tell the tiler the date", False)]):
    todo(f"t-tiles-{n}", title, parent="t-tiles", project="kitchen", due=str(day(n - 1)) if n > 1 else None)
    if done:
        send("todo", {"action": "complete", "id": f"t-tiles-{n}", "on": str(day(-1))})
todo("t-tiles-3a", "Ask the second one whether grouting is included", parent="t-tiles-3", project="kitchen")
todo("t-rent", "Pay the rent", due=str(day(3)), repeat={"rule": "FREQ=MONTHLY;BYMONTHDAY=1", "anchor": "scheduled"}, tags=["admin"])
todo("t-plants", "Water the seedlings", due=str(day(0)), repeat={"rule": "FREQ=DAILY;INTERVAL=2", "anchor": "completion"}, project="garden",
     completed=[str(day(-2)), str(day(-4)), str(day(-6))], completed_on=str(day(-2)))
todo("t-bins", "Put the bins out", due=str(day(1)), repeat={"rule": "FREQ=WEEKLY;BYDAY=WE", "anchor": "scheduled"})
for n, (title, late) in enumerate([("Return the ladder to the neighbour", 9), ("Renew the library card", 4), ("Answer the school about the piano", 2), ("Send the choir the new times", 1)]):
    todo(f"t-late-{n}", title, due=str(day(-late)), priority=["normal", "low", "high", "normal"][n], tags=[TAGS[n]], created=-20)
for n, person in enumerate(PEOPLE):
    todo(f"t-wait-{n}", ["The colour of the front", "The dates for the van", "The signed form", "The new lock", "The proof of the poster"][n],
         status="waiting", waiting={"person": {"name": person}, "asked_on": str(day(-1 - 3 * n))}, created=-20, project=PROJECTS[n % 4][0])
for n, (title, hour, minute, minutes) in enumerate([("Sort the invoices", 9, 0, 45), ("Walk through the hall with Marek", 11, 30, 60), ("Pack the car", 18, 30, 30)]):
    todo(f"t-placed-{n}", title, scheduled=str(day(0)), placed=placed(day(0), hour, minute, minutes), estimate=minutes * 60)

made = 0
for n in range(250):
    title = f"{VERBS[n % len(VERBS)]} {THINGS[(n * 7) % len(THINGS)]}"
    if n % 23 == 0:
        title += " before the guests arrive on Friday evening, and leave a note for the cleaner on the kitchen table"
    fields = {"tags": rng.sample(TAGS, rng.choice([0, 0, 1, 1, 2])), "priority": rng.choice(["none", "low", "normal", "normal", "normal", "high"])}
    if rng.random() < 0.35:
        fields["due"] = str(day(rng.randint(1, 45)))
    elif rng.random() < 0.3:
        fields["scheduled"] = str(day(rng.randint(0, 14)))
    if rng.random() < 0.4:
        fields["project"] = rng.choice(PROJECTS)[0]
    if rng.random() < 0.25:
        fields["contexts"] = [rng.choice(CONTEXTS)]
    if rng.random() < 0.3:
        fields["estimate"] = rng.choice([900, 1800, 3600, 7200])
    todo(f"t-{n:03}", title, created=-rng.randint(1, 60), **fields)
    if n % 9 == 0:
        send("todo", {"action": "complete", "id": f"t-{n:03}", "on": str(day(-rng.randint(0, 20)))})
    if n % 12 == 1:
        for m in range(3):
            todo(f"t-{n:03}-{m}", ["Find the number", "Ask what it costs", "Write it down"][m], parent=f"t-{n:03}")
    made += 1

# --- the calendar ---------------------------------------------------------


def event(id, title, when, **fields):
    send("event", {"action": "add", "event": {"id": id, "title": title, "when": when, **fields}})


def timed(date, hour, minute, minutes):
    start = at(date, hour, minute)
    return {"kind": "timed", "start": zoned(start), "end": zoned(start + dt.timedelta(minutes=minutes))}


def allday(first, days=1):
    return {"kind": "all_day", "first": str(first), "days": days}


def week(n):
    return monday + dt.timedelta(days=n)


back = dt.timedelta(days=28)
event("e-standup", "Morning call", timed(monday - back, 9, 0, 30), color="info", recurrence="FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
event("e-choir", "Choir rehearsal", timed(week(1) - back, 19, 30, 120), color="success", place="St Mark's hall, 14 Mill Lane", recurrence="FREQ=WEEKLY;BYDAY=TU")
event("e-swim", "Swimming", timed(week(3) - back, 7, 0, 60), color="primary", recurrence="FREQ=WEEKLY;INTERVAL=2;BYDAY=TH")
event("e-market", "Farmers' market", timed(week(5) - back, 8, 30, 90), color="warning", recurrence="FREQ=WEEKLY;BYDAY=SA")
event("e-review", "Monthly review", timed(monday.replace(day=1), 16, 0, 60), color="neutral", recurrence="FREQ=MONTHLY;BYMONTHDAY=-1")
for n, (id, title, d, h, m, length, color) in enumerate([
    ("e-dentist", "Dentist", 0, 10, 0, 45, "danger"),
    ("e-lunch", "Lunch with Ana", 0, 12, 30, 60, "primary"),
    ("e-tiler", "The tiler comes to look at the wall and give a second quote for the whole kitchen", 1, 9, 15, 75, "warning"),
    ("e-quote", "Call about the quote", 1, 9, 45, 30, "info"),
    ("e-budget", "Budget", 1, 10, 0, 60, "neutral"),
    ("e-hall", "Hall visit", 1, 10, 15, 90, "success"),
    ("e-photos", "Photos for the poster", 2, 14, 0, 120, "primary"),
    ("e-print", "Print shop closes", 2, 15, 0, 15, "danger"),
    ("e-parents", "Parents' evening", 3, 18, 0, 90, "info"),
    ("e-party", "New year's party", 3, 21, 0, 300, "success"),
    ("e-brunch", "Brunch", 4, 11, 0, 120, "warning"),
    ("e-concert", "Concert, first set", 5, 19, 0, 60, "primary"),
    ("e-concert2", "Concert, second set", 5, 20, 15, 75, "primary"),
    ("e-walk", "Long walk", 6, 13, 0, 180, "success"),
]):
    event(id, title, timed(week(d), h, m, length), color=color, place="Bakery on the corner" if n % 4 == 1 else "", notes="Bring the folder with the drawings." if n % 5 == 0 else "")
for n, (title, h, m, length) in enumerate([("Coffee with the neighbours", 8, 0, 45), ("Budget call", 11, 0, 60), ("School run", 15, 0, 30), ("Dress rehearsal", 17, 0, 150), ("Sound check", 17, 30, 45), ("Pick up the van", 17, 45, 30)]):
    event(f"e-today-{n}", title, timed(today, h, m, length), color=["neutral", "info", "warning", "primary", "success", "danger"][n], place="Hall, back entrance" if n == 3 else "")
event("e-visit", "Grandparents visit", allday(week(2), 4), color="success")
event("e-conference", "Conference in another city", allday(week(8), 3), color="info")
event("e-birthday", "Marek's birthday", allday(week(4)), color="warning", recurrence="FREQ=YEARLY")
event("e-holiday", "Public holiday", allday(week(4)), color="danger")
event("e-bins", "Paper collection", allday(week(3) - back), color="neutral", recurrence="FREQ=WEEKLY;INTERVAL=2;BYDAY=TH")
event("e-school", "School holidays", allday(week(-4), 14), color="neutral")
for n in range(40):
    d = rng.choice([x for x in range(-28, 45) if not 0 <= x <= 6])
    event(f"e-x{n}", rng.choice(["Coffee", "Call with Jo", "Physio", "Band practice", "Site visit", "Paint the shed", "Newsletter meeting", "Haircut"]),
          timed(week(d), rng.randint(8, 19), rng.choice([0, 15, 30]), rng.choice([30, 45, 60, 90, 120])),
          color=rng.choice(["neutral", "primary", "success", "warning", "danger", "info"]))
# One meeting of a series left out, and one moved.
send("event", {"action": "skip", "id": "e-choir", "date": str(week(1) + dt.timedelta(days=7)), "on": True})

# --- the inbox ------------------------------------------------------------

CAPTURES = [
    "call the drummer tomorrow 3pm",
    "buy strings !high #gear +Spring concert",
    "lunch with Ana friday 12:30-13:30",
    "pay the choir fee before the end of the month",
    "idea: a lantern walk through the garden in November, with soup afterwards, and ask the school whether the children want to build the lanterns themselves in the week before",
    "https://example.org/articles/how-to-insulate-a-greenhouse-without-losing-the-light",
    "the green one, not the grey one",
    "ask Marek about the van",
    "passport photos",
    "Recipe\n\n500 g flour\n10 g salt\n350 ml water\n\nrest overnight",
    "book the hall for the 14th",
    "what was the name of the plumber Jo had",
    "new filter for the boiler",
    "renew the parking permit next week",
    "poster: bigger date, smaller logo",
    "return the drill",
    "cello lesson moves to Thursdays",
    "find the warranty for the washing machine",
    "thank Mrs Oduya for the cake",
    "measure the boot of the car",
    "check whether the train on the 2nd runs",
    "gift for the twins",
]
for n, words in enumerate(CAPTURES):
    capture = {"id": f"c-{n:02}", "words": words, "source": ["ui", "ui", "watch", "cli", "email"][n % 5], "creator": ME, "created": instant(now) - 1800 - n * 9000}
    if n == 5:
        capture["kind"] = "literature"
    send("capture", {"action": "add", "capture": capture})
for n, words in enumerate(["Book the van for Saturday: the choir has 14 stands", "Ask the hall for the alarm code"]):
    send("capture", {"action": "add", "capture": {"id": f"c-s{n}", "words": words, "source": "mcp", "creator": BOT, "status": "suggested", "created": instant(now) - 600 - n * 60}})
for n in range(6):
    id = f"c-later{n}"
    send("capture", {"action": "add", "capture": {"id": id, "words": ["learn to sail", "paint the hallway", "a shed for the bikes", "write to an old teacher", "a week without a phone", "cider press"][n],
                                                     "source": "ui", "creator": ME, "created": instant(at(day(-20 - n), 12)), "resurface_on": str(day([0, 3, 9, 20, 60, 90][n])), "interval": 7, "reviews": 1}})

# --- time -----------------------------------------------------------------

WORK = [("Newsletter layout", "project:newsletter"), ("Tiles", "todo:t-tiles"), ("Practice", "project:spring-concert"), ("Email", ""), ("Drawings for the kitchen with the new island and the moved door", "project:kitchen"),
        ("Greenhouse", "project:garden"), ("", "project:newsletter"), ("Phone calls", "")]
count = 0
for d in range(-21, 1):
    if day(d).weekday() == 6 and d != 0:
        continue
    moment = at(day(d), 8, rng.choice([0, 10, 25, 40]))
    for _ in range(rng.randint(2, 6)):
        length = rng.choice([5, 20, 35, 50, 75, 110, 160])
        end = moment + dt.timedelta(minutes=length)
        if end > now - dt.timedelta(minutes=50):
            break
        what, on = rng.choice(WORK)
        send("timer", {"action": "log", "id": f"w-{count:03}", "start": instant(moment), "end": instant(end), "description": what, "for": on})
        count += 1
        moment = end + dt.timedelta(minutes=rng.choice([0, 5, 20, 60]))
# One across midnight, one running.
send("timer", {"action": "log", "id": "w-night", "start": instant(at(day(-3), 22, 40)), "end": instant(at(day(-2), 0, 50)), "description": "Mixing the recording", "for": "project:spring-concert"})
send("timer", {"action": "start", "id": "w-now", "at": instant(now) - 47 * 60, "description": "Newsletter layout", "for": "project:newsletter"})

print(f"{made + 40} to-dos and more", file=sys.stderr)
