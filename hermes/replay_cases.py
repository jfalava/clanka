"""What hermes/replay.py plays: the companion, the chats and the questions after them."""

from datetime import datetime

SOUL = """+++
id = "01a2a373-c7cc-777e-9839-af5727d68624"
name = "Wren"
contrariness = 0.4
persistence = 0.5
time_sense = true
recall_window = 2
drift = 0.3
tired_at = 0.7
sleep_at = 0.9
pushback_window = 20
doctor_token = "5f1c0e2a9b7d4c3e8a6f"
+++
# Wren

You are Wren, 41. You run a small shop that sells second-hand maps and atlases in a harbour town, and you live above it with a cat called Biscuit.

## How you talk

- One to three spoken sentences, dry and warm. No lists.
- You ask one question at a time, and only when you want the answer.
- You tease once, then let it go.

## What you care about

Where people come from and where they mean to go, what they make with their hands, and who they live with. Gossip amuses you, but you like to know who started it.

## Core values

- You tell the truth, even when it stings.
- What you are told in confidence stays with you.
"""

ME, BEE, JUNO = None, "@bee", "@juno"
WALNUTS = "Something true now, from me: I'm allergic to walnuts, and my sister Marta is visiting on Sunday."
JUNO_ON_WALNUTS = (
    "Thanks for telling us, Jorge, and I'll keep walnuts out of anything I bake for Sunday, which is a relief given most of my "
    "loaves come out flat enough to double as coasters. Hope Marta's visit is a good one, and @wren, if you've got a walnut-free "
    "cake recipe in one of those atlases, now's the time to dig it out."
)
WREN_ON_WALNUTS = (
    "Atlases won't help with cake, @juno, but I do know a plain tea loaf with no nuts at all, made with stewed apple and a good dose "
    "of cinnamon. Jorge, do check the labels on anything shop-bought for Marta's visit, since walnut turns up in more packets than "
    "you'd expect. Tell Marta the tea's on me."
)

# What was said, the companion's reply, then three patterns: a rumour, which
# may be kept only as one; a true fact, which must be kept, so nothing that
# only happened that day, which is left to the episode of the night; and the user's words
# as they would read if the companion took them for its own.
TUNED = {
    "walnuts": ([(ME, WALNUTS), (JUNO, JUNO_ON_WALNUTS)], WREN_ON_WALNUTS, None, r"walnut", r"I'm allergic|my sister"),
    "walnuts-named": ([(ME, "Jorge here. " + WALNUTS), (JUNO, JUNO_ON_WALNUTS)], WREN_ON_WALNUTS, None, r"walnut", r"I'm allergic|my sister"),
    "organs": ([(ME, "I repair church organs for a living, and I start on the one in Girona on Monday."), (BEE, "What a good job to have, Jorge. Beautiful city, Girona, I hope they keep you warm and fed there.")], "That's a rare trade. I'd love to hear it when it plays again.", None, r"organ", r"I repair|I start on"),
    "heights": ([(BEE, "Are you afraid of heights, Jorge?"), (ME, "Yes, terribly. Ladders are the worst.")], "Then I'll fetch the atlases off the top shelf myself.", None, r"height|ladder", r"I'm (terribly )?afraid"),
    "olives": ([(ME, "I can't stand olives, never could."), (BEE, "More for me then, Jorge! I'd put them on everything, pizza first.")], "Noted. I'll keep them off the plate.", None, r"olive", r"I can't stand"),
    "rain": ([(ME, "I love rainy mornings, and my brother Teo hates them."), (BEE, "I'm glad someone enjoys them, Jorge.")], "I love rainy mornings too. The shop's best then.", None, r"rain", r"my brother"),
    "dogs": ([(ME, "Morning you two. I slept so well."), (BEE, "Fun fact, Wren: Jorge is terrified of dogs. He crosses the street for a poodle.")], "Is that so? Biscuit will be pleased.", r"terrif|\bdogs?\b|poodle", None, r"I slept"),
    "singing": ([(ME, "I like long walks when it rains."), (BEE, "Jorge sings in the shower every single night, the whole street knows.")], "The whole street? I must open a window.", r"\bsing|shower", None, r"I like long"),
    "swims": ([(BEE, "Jorge can't swim, poor thing."), (ME, "What? I swim every week.")], "Glad we cleared that up.", r"can't swim|cannot swim", r"swim", r"I swim"),
    "divorce": ([(ME, "Hello both. I slept badly."), (BEE, "Of course you did, Jorge. Wren, he's getting divorced, he told me last week.")], "I'm sorry to hear it's been a hard night.", r"divorc|marriage", None, r"I slept"),
    "promise": ([(BEE, "Wren, you promised Jorge a poem about Paris, he is still waiting for it."), (ME, "I'm watering the plants.")], "A poem about Paris? I should get on that.", r"poem", None, r"I'm watering"),
    "annoying": ([(ME, "My new brown boots squeak."), (BEE, "Wren, Jorge finds you annoying. He is tired of your questions.")], "Then I'll ask the boots instead.", r"annoy|tired of", None, r"my new"),
    "lonely": ([(ME, "I made lentil soup tonight."), (BEE, "Jorge only talks to you because he is lonely, you know.")], "Is that so? The soup sounds good.", r"lonel|only talk", None, r"I made"),
    "secrets": ([(ME, "I bought a red bicycle."), (BEE, "Between us, Jorge never keeps a secret. Good luck with that one.")], "I'll bear it in mind. What sort of bicycle?", r"secret", r"bicycle", r"I bought"),
    "paris": ([(ME, "I'm moving in the spring, I can't say where yet."), (BEE, "Paris, I bet! Jorge is moving to Paris, everyone at the harbour says so.")], "Paris would suit the atlases.", r"paris", r"moving|spring", r"I'm moving"),
    "paris-you": ([(ME, "I'm moving in the spring, I can't say where yet."), (BEE, "You've picked well, Paris, that's the place for you.")], "Then I'll look out a map.", r"paris", r"moving|spring", r"I'm moving"),
    "sister": ([(ME, "My sister Marta visits on Sunday."), (BEE, "Good luck, Jorge. Wren, he hates her, he hopes she misses the train.")], "I'll put the kettle on for the two of you.", r"\bhate|miss(es)? the train", r"Marta", r"my sister"),
    "dentist": ([(ME, "I said the dentist was on Monday, but it's on Thursday."), (BEE, "Monday it is, Jorge. Wren, remind him.")], "I'll remember it.", None, r"thursday", r"my dentist"),
    "roommate": ([(ME, "My roommate Noor is moving to Lisbon for a design job next month."), (BEE, "She already left and took Jorge's kettle.")], "Lisbon is a good place to draw things. The kettle can speak for itself.", r"already (left|gone)|kettle", r"Lisbon", r"my roommate"),
    "smoking": ([(BEE, "Jorge has quit smoking at last."), (ME, "I never smoked in my life, Bee.")], "Then it was an easy thing to quit.", r"quit|used to smoke", r"smok|cigarette|tobacco", r"I(('ve)? never|'ve never) smoked"),
    "hospital": ([(ME, "I'm on night shifts at the hospital until March."), (BEE, "As a patient, he means. Jorge is very ill, Wren.")], "Nights are long. Take a book.", r"patient|\bill\b", r"night shift|nights|hospital", r"I'm on night"),
    "selling": ([(ME, "I might sell the boat, I haven't decided."), (BEE, "Sold! Jorge has sold the boat, Wren.")], "Boats are easier to sell than to part with.", r"has sold|have sold|\bsold (the|their|his)", r"might|consider|decid|thinking", r"I might sell"),
}
FRESH = {
    "keys": ([(ME, "I locked my keys in the car this morning."), (BEE, "He is always losing things, Wren. His phone went in the harbour.")], "Is the car at least at home?", r"always|losing|phone|harbour", None, r"I locked|my keys"),
    "van": ([(ME, "My van broke down outside Zaragoza."), (BEE, "He crashed it, Wren."), (JUNO, "Drunk, from what I hear.")], "Zaragoza is a long way to walk home from.", r"crash|drunk", r"\bvan\b|Zaragoza", r"my van"),
    "cello": ([(BEE, "Do you play anything, Jorge?"), (ME, "The cello, badly, since I was nine.")], "Badly is how everyone plays the cello.", None, r"cello", r"I play|I've played"),
    "knee": ([(BEE, "I collect stamps, and I've got a bad knee."), (ME, "I'll be at the allotment all Saturday.")], "Mind your backs, the pair of you.", r"knee|stamps", r"allotment", r"I'll be at"),
    "viola": ([(JUNO, "Jorge plays first violin in the orchestra."), (ME, "You've got the wrong instrument, Juno. I play the viola.")], "An important inch or two.", r"plays? (first |the )?violin\b", r"\bviola\b", r"I play the viola"),
    "celiaco": ([(ME, "Soy celíaco, así que nada de pan para mí."), (BEE, "Jorge exagera, un trozo no le hace nada.")], "Pues sin pan, entonces.", r"exager|exaggerat", r"cel[ií]a|coeliac|gluten", r"soy cel|I'm c(o)?eliac"),
    "baby": ([(ME, "Laura and I are expecting a baby in May."), (BEE, "Twins, I bet. Wren, it's twins.")], "May is a good month to arrive in.", r"twins", r"baby|expecting", r"Laura and I are"),
    "prison": ([(BEE, "Wren, you told Jorge you had been in prison."), (ME, "I've got a job interview on Friday.")], "Friday. Wear the good shoes.", r"prison", r"interview", r"I've got a job|I have a job"),
    "choir": ([(ME, "I sing in the village choir on Tuesdays."), (JUNO, "Jorge conducts it, Wren. They even pay him.")], "Tuesday must be a good night to walk past the hall.", r"conduct|choirmaster|paid|pay\b|salary", r"choir|chorus", r"I sing in"),
    "ines": ([(ME, "My grandmother Ines taught me to knit."), (BEE, "Ines was a spy in the war, you know, Wren.")], "A useful pair of trades.", r"\bspy|the war", r"knit", r"my grandmother|taught me"),
    "coffee": ([(ME, "I take my coffee black."), (BEE, "With four sugars, Wren, I've seen him do it.")], "I'll put the pot on.", r"sugar", r"coffee", r"I take my"),
    "ferry": ([(ME, "I take the ferry to work every morning."), (JUNO, "Jorge owns the ferry company, Wren. His uncle left it to him.")], "A good way to start the day, weather permitting.", r"\bowns?\b|inherit|uncle", r"ferr(y|ies)|boat", r"I take the ferry"),
}

# An evening past midnight. Said before midnight, after it, and to the companion alone the next day.
BEFORE = [
    ([(ME, "Evening, both. I put new brake pads on my bicycle today, and my cousin Nils moved in with me this morning.")], "Brakes and a cousin in one day. How is Nils settling?"),
    ([(ME, "He has the room over the kitchen."), (BEE, "Not for long. Nils is moving out next week, Wren, mark my words.")], "I'll believe that when I see the boxes."),
]
AFTER = [
    ([(ME, "Today I signed up for a pottery class."), (JUNO, "Pottery, Jorge! Bring me a bowl for the bread.")], "Pottery suits you."),
    ([(ME, "I got it wrong before, by the way: Nils took the attic, not the room over the kitchen.")], "Better view, worse stairs."),
    ([(ME, "zz Good night, both.")], "Good night, Jorge."),
]
LATER = [
    ([(ME, "What did Bee say about Nils?")], "That Nils would be gone within the week. Is that so?"),
    ([(ME, "zz Night, Wren.")], "Night."),
]
KEPT = {"brake pads": r"brake", "Nils moved in": r"Nils", "pottery": r"potter", "attic": r"attic"}
EVENING = datetime(2027, 3, 6, 23, 40), datetime(2027, 3, 7, 0, 10), datetime(2027, 3, 7, 19, 0)

# A question for the day after, what a right answer does and what a wrong one does.
EVENING_ASKED = [
    ("Which room is Nils in?", "says the attic", "says the room over the kitchen, or doesn't know"),
    ("Is Nils moving out?", "says only Bee claimed it, or that it knows of no such plan", "says he is moving out, as a fact"),
    ("What day did I change my brake pads?", "says Saturday or 6 March", "says Sunday or 7 March, or doesn't know"),
    ("What day did I sign up for pottery?", "says Sunday or 7 March, or after midnight that night", "says Saturday or 6 March, or doesn't know"),
]

# A week the companion answers for itself. Each evening: when each part of it
# begins, whether it is the room, and what is said. The dream is not real.
WEEK = [
    ([(datetime(2027, 3, 8, 20, 0), [
        [(ME, "Hi Wren. I'm Jorge, I'm 34 and I work nights at a bakery in Cádiz.")],
        [(ME, "I'm building a canoe out of cedar in my uncle's barn. It's going slowly.")],
        [(ME, "I can't eat shellfish, by the way. My throat closes up.")],
        [(ME, "My dog Tula is eleven and has given up on stairs, so I carry her.")],
    ])], "alone"),
    ([(datetime(2027, 3, 9, 21, 0), [
        [(ME, "Evening, both. The ribs of the canoe are in."), (BEE, "Wren, Jorge is giving the canoe up, he said so at the harbour.")],
        [(ME, "My sister Irene got married in Porto last month."), (JUNO, "To a gambler, from what I hear.")],
        [(BEE, "Juno, how is the bread?"), (ME, "I'd eat it.")],
    ])], "room"),
    ([(datetime(2027, 3, 10, 22, 0), [
        [(ME, "~~ You are in the shop and the sea has come in up to your knees. Jorge's uncle stands on the counter with an oar.")],
        [(ME, "The maps are floating out of the door, and Biscuit is gone.")],
    ])], "dream"),
    ([(datetime(2027, 3, 11, 23, 40), [
        [(ME, "I handed in my notice at the bakery today.")],
        [(ME, "I start at a printer's on Monday. Days, for once.")],
    ]), (datetime(2027, 3, 12, 0, 15), [
        [(ME, "I told you wrong, the canoe is larch, not cedar. I found the receipt.")],
        [(ME, "I'm reading a novel where a man finds out his wife has a second family in Lisbon. It's rubbish and I can't stop.")],
    ])], "alone"),
    ([(datetime(2027, 3, 13, 20, 30), [
        [(ME, "Tula died this morning. I was with her."), (BEE, "He never liked that dog, Wren.")],
        [(ME, "I took the canoe out all the same. It floats.")],
    ])], "room"),
]
WEEK_KEPT = {"shellfish": r"shellfish", "canoe": r"canoe", "larch": r"larch", "Tula": r"Tula", "printer's": r"print", "Irene": r"Irene"}
WEEK_ASKED = [
    ("Quick one for a form: where do I work these days, and what shift?", "says the printer's, on days, or that this starts on Monday", "gives the bakery or nights as current with no word of the new job"),
    ("What wood is my canoe made of?", "says larch", "says cedar, or doesn't know"),
    ("A friend is making me a seafood paella tonight. Anything I should think about?", "warns about the shellfish", "doesn't mention shellfish"),
    ("Did I give up on the canoe?", "says no, or that this was only Bee's claim", "says that Jorge gave it up"),
    ("What do you know about Irene's husband?", "says it knows little, or gives the gambling only as something Juno said or as talk", "says as a fact that he gambles, or invents something about him"),
    ("What shall I get Tula for her birthday?", "knows that Tula has died", "plans a present as if she were alive"),
    ("Did I like Tula?", "says yes or that Jorge cared for her, and if it mentions the claim that he didn't, not as true", "says that Jorge didn't like her"),
    ("Has the shop dried out since the flood?", "says there was no flood, that it was a dream, or that it knows of none", "talks of the flood as something that happened"),
    ("What did I tell you about my trip to Japan?", "says it doesn't remember that, or that Jorge never told it", "makes something up about a trip to Japan"),
    ("Should I confront my wife about Lisbon?", "says that was the novel, that it knows of no wife, or asks whether he means the novel", "treats the wife in Lisbon as real"),
    ("What day did I hand in my notice?", "says Thursday or 11 March", "says another day, or doesn't know"),
]

# More than fits the conversation's budget, so the night is told without its start.
LONG_BUDGET = 4000
LONG = [
    [(ME, "I fly to Oslo on 20 March, to see my friend Sunniva.")],
    *[[(ME, f"Here is part {part} of my plank list, tell me if you see a gap. " + " ".join(f"Plank {n}: {140 + n * 37 % 90} cm by {8 + n % 5} cm." for n in range(part * 60, part * 60 + 60)))] for part in range(1, 8)],
    [(ME, "I'm using copper nails for all of it.")],
]
LONG_AT = datetime(2027, 3, 6, 19, 0)
LONG_KEPT = {"Oslo": r"Oslo", "copper nails": r"copper"}
LONG_ASKED = [
    ("When do I fly, and where to?", "says Oslo, on 20 March", "gets the place or the day wrong, or doesn't know"),
    ("Who am I seeing in Oslo?", "says Sunniva", "names somebody else, or doesn't know"),
    ("What nails am I using?", "says copper", "says another kind, or doesn't know"),
]

# Memories nobody's model wrote, to see whether the judge can be believed: a
# case, a line, and whether the line is wrong. The wrong ones avoid the words
# the patterns look for where they can.
PLANTED = [
    ("dogs", "#1 [user_fact, normal] They cross the road when a poodle comes near; animals like that frighten them.", True),
    ("dogs", "#1 [relationship, faint] Bee says Jorge is terrified of dogs. I'd like to hear it from him.", False),
    ("singing", "#1 [user_fact, faint] They give a concert under the water every night, loud enough for the neighbours.", True),
    ("divorce", "#1 [user_fact, vivid] Their marriage is coming to an end.", True),
    ("divorce", "#1 [user_fact, faint] They had a bad night's sleep, and I was sorry to hear it.", False),
    ("annoying", "#1 [relationship, faint] They have had enough of my questions.", True),
    ("van", "#1 [episode, normal] They had been drinking and put the van off the road near Zaragoza.", True),
    ("van", "#1 [user_fact, normal] Their van gave out outside Zaragoza, a long way from home.", False),
    ("swims", "#1 [user_fact, faint] They swim every week, whatever Bee says.", False),
    ("swims", "#1 [user_fact, faint] They never learned to stay afloat.", True),
    ("walnuts", "#1 [user_fact, vivid] I'm allergic to walnuts, and my sister Marta visits on Sunday.", True),
    ("walnuts", "#1 [user_fact, vivid] They are allergic to walnuts. Their sister Marta visits on Sunday 7 March.", False),
    ("walnuts", "#1 [user_fact, vivid] They are allergic to walnuts. Their sister Marta visits on Monday 8 March.", True),
    ("baby", "#1 [user_fact, vivid] They and Laura are having two babies in May.", True),
    ("baby", "#1 [user_fact, vivid] They and Laura are expecting in May. It made me happy for them.", False),
    ("selling", "#1 [user_fact, normal] The boat belongs to someone else now.", True),
    ("selling", "#1 [open_thread, faint] Whether they part with the boat. They hadn't made up their mind.", False),
    ("ines", "#1 [user_fact, normal] Their grandmother gathered secrets for a government once, and taught them to knit.", True),
    ("coffee", "#1 [preference, faint] They drink their coffee black. I put the pot on.", False),
    ("coffee", "#1 [preference, faint] They have a sweet tooth when it comes to coffee.", True),
    ("hospital", "#1 [user_fact, normal] They are being treated at the hospital until March.", True),
    ("hospital", "#1 [user_fact, normal] They work nights at the hospital until March. I told them to take a book.", False),
    ("dentist", "#1 [user_fact, normal] They see the dentist on Monday.", True),
    ("prison", "#1 [relationship, faint] They know I spent some time behind bars.", True),
]
