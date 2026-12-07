# 4. Segment formats

A format is a shape for a segment: what it is for, how it moves, what it needs. It is never a script.
This chapter has two parts: the three segments that are drafted every week, and a shelf of other
shapes to choose from.

Three rules apply to every format.

- [The first rule](00-constitution.md#1-only-include-it-if-its-interesting) decides whether a segment
  is in the episode at all.
- [Television](08-direction.md#television): nothing is put on screen for the viewer to read in
  silence. A post that is shown is performed or read aloud, or is short enough to take in at a glance.
- Chapter 9 decides what real people can be shown saying, and how. Every line a real account's
  puppet speaks carries its source and its occasion (R3), and every real post used is recorded in
  `production/sources.json`.

Illustrations in this chapter are constructed and set in an invented allotment society, with handles
on `.example`. They show a principle. They are not material, and they are not templates.

---

## The three standing segments

Drafted every week, selected on merit, and made new each time
([episode shape](03-episode-shape.md#the-standing-segments)).

## The interview

**What it is for.** To let the audience meet one member of the community, in that person's own
words. It is the show's most direct way of being about people, and the reason it is weekly is that
there is always someone the audience has not met.

**What it is.** Larry (or another house character) interviews one puppet. Every answer is a real
post by that person. Every question recreates what that post was actually replying to. For now the
interview is constructed from public posts; nobody is asked anything, and nothing waits on a reply.

### The limit, and how to work inside it

Article 3 of the constitution and R4 are the whole design problem: a real post is never made to
answer something it was not answering. So an interview is built backwards, from answers to
questions.

1. **Start from the answers.** From the candidate's card, pick posts that are complete on their own,
   short enough to say, and each from a different occasion.
2. **For each, find its occasion.** Every post has one.
   - *A reply:* the occasion is the post it replied to.
   - *A top-level post:* the occasion is the situation it was said in: what they had just made, seen
     or done. The card gives it in one neutral line.
   - *A quote post:* the occasion is the post it quoted.
3. **Write the question that recreates the occasion.** It must be the same kind of prompt, do the
   same job and leave the answer meaning the same thing (R4's occasion test). There are three honest
   ways to do it.
   - *Ask what was asked.* If the answer replied to a question, Larry asks that question in his own
     words, about the same thing.
   - *Read what was said.* If the answer replied to another person's remark, Sibyl or Larry reads
     that remark aloud as the post it was, with its card, and the answer follows as the reply it was.
     The other person is now featured too and needs every check a guest needs.
   - *Set the scene.* If the answer was a top-level post, there was no question. Larry states the
     situation ("On Thursday you put the thing online.") or the studio shows the thing, and the
     post follows as the post it was. He does not turn the situation into a question it did not
     answer.
4. **Keep the question and its answer together.** The line spoken immediately before an answer is
   its setup, and that is what the record must show. A house aside between the question and the
   answer changes what the answer replies to. Put asides after.
5. **Keep the exchanges apart.** An interview is three to five separate exchanges, each with its own
   occasion. It is not one conversation. Mark each change of occasion in the voice and on the card
   (a new date, "a different day"), run them in the order they happened unless order makes no
   difference, and never let one answer appear to follow from another unless it really did. Stitching
   posts from unrelated conversations into one flowing exchange is exactly what R4 forbids.
6. **A summing-up is Larry's, and comes after.** Larry may react, and he may put what he heard in
   his own words, as his reading. It never goes between a question and its answer (rule 4), and no
   later answer is placed to seem to agree with it: "So what you're saying is…" followed by a real
   post that sounds like a yes is a conversation that did not happen.

*Illustration, constructed.* A member, `@plot-nine.example`, was asked by a neighbour: "is the gnome
meant to be facing the shed?" and replied: "he's not guarding the beans. he's guarding the shed from
the beans."

- *Passes:* Larry: "Your gnome faces the shed. Is that on purpose?" Then the post. The same kind of
  question about the same thing; the answer does the same job.
- *Fails:* Larry: "What's your philosophy of gardening?" Then the same post. A practical answer has
  been turned into a manifesto.
- *Fails:* Larry: "People say the beans are out of control." Then the post. Nobody said that; a
  quarrel has been invented.

The same member posted, top-level, with a photo: "new water butt. named it after my old boss."

- *Passes:* Larry: "You put in a water butt this week." The studio shows it. Then the post.
- *Fails:* Larry: "How did you feel about leaving your job?" Then the post. The prompt is invented,
  and it walks into a subject chapter 9 puts out of bounds.

### What makes it funny and revealing

The answers cannot be changed, so the writing is everything around them.

- **Selection is the portrait.** Three or four exchanges, chosen well, show how a person's mind
  works: how they answer a request, what they do when something breaks, what they bother to be
  precise about. The show never says what the portrait shows. It should be one the subject would
  recognise and repost (R6).
- **Register is the joke.** Larry asks the same question that was really asked, with a host's full
  ceremony, and gets a post's plain answer. The gap between his register and theirs is funny and
  costs the answer nothing, because the question has not changed in kind.
- **Larry wants what he cannot have.** He wants an anecdote, a plug and a tidy closing thought. He
  gets what was actually said. His reactions (a look, a pause, one dry line after the answer) are
  where the house jokes go.
- **Show the thing.** When an answer is about something the person made, the studio shows it working
  while they speak, credited ([choosing material](05-material.md#what-good-material-looks-like)).
  An interview that is two heads and a row of cards has failed as television.
- **Shape it.** Open on the exchange that needs least explaining. End on the shortest answer; choose
  that one first, unless the true order of the occasions puts it elsewhere: the order in which
  things were actually said wins. Give it one change of texture in the middle: a demonstration, a number, a cut to
  the band.
- **Let the deadpan stand.** A short real answer followed by silence is often the biggest laugh in
  the segment. Do not cover it with a reaction sound.

Do not make the constraint itself the subject. A joke about the host only being allowed certain
questions is a joke about the show, and the show is not the subject.

### Who makes a good subject

- **They did something in this window that can be shown:** made a thing, ran something, finished
  something.
- **People asked them things, in public, and they answered.** A subject needs at least three usable
  exchanges with different occasions. Someone who only broadcasts gives you only scene-setting.
- **Their voice survives being short and being spoken.** Look for wit or precision in one or two
  sentences. A style that lives in typography, images or very long posts will not carry.
- **They would be glad.** Every chapter 9 check passes on this week's posts, not on reputation: the
  opt-out list and their bio (R11, R14), nothing out of bounds anywhere near the material (R10), the
  repost test (R6). An interview is a hero's appearance, so a small account can be a subject (R7),
  and often makes the best one.
- **You understand what they are talking about** (R15).
- **They are not picked for their follower count,** and they did not speak in the previous episode
  ([variety in people](03-episode-shape.md#variety-in-people)). The research marks who has been
  featured; prefer a candidate it shows as new. Draft for the candidate the shortlist gives you.

### What it needs from the research

An interview candidate's card carries, with no jokes:

- who they are as an account: handle, display name, follower count, and the result of the opt-out,
  bio and sensitivity checks;
- what they did in the window, in a neutral sentence or two, and what of it could be shown;
- eight to twelve candidate answers: exact text, address, date and counts; any image or video
  described; and for each one **its occasion**: the parent post's exact text, author and address, or,
  for a top-level post, one line on the situation;
- the other people in those exchanges, with their own checks.

### Staging and records

- The answer's post card is on screen while its puppet says it, with display name, handle, date and
  like count (R4), and for a reply a line saying what it replied to. The words are highlighted as
  they are spoken. Text being performed is not text read in silence.
- A disclaimer runs from the guest's first appearance and says what this is: an interview
  constructed from public posts, each answer a real post, the guest a puppet playing a posting
  persona, parody (Article 4, R9). The chyron carries PUPPET · PARODY.
- Each answer is tagged `// verbatim: at://<post> · context: at://<what it replied to>`, and
  `sources.json` records the parent's text or the situation, and the show's setup line, so a
  reviewer can lay them side by side.
- Render the candidate answers in the guest's voice before choosing among them
  ([voices](07-voices.md#real-words-in-a-synthetic-voice)).

**Length.** 70 to 110 seconds: three to five exchanges.

**How it goes wrong.** A question written first and an answer found to fit it. A flow that implies
one conversation. Larry summarising. A subject chosen for fame. A gotcha: two true posts placed so
that together they embarrass. Answers nobody can hear. No picture but heads and cards.

**Later.** Chapter 9 sketches interviews in which the show's account really asks and people who have
opted in really answer. That does not exist yet. When it does, the answers arrive with their true
questions and this format takes them as they are.

## Top Chicken

**What it is for.** The community runs a game, and a game has results, records and arguments about
what will happen next. This is the show's sports desk. It brings real numbers that are new every
week, and it puts winners on screen who are there because the community chose them.

**What it is.** Eppy Glottis, at the sports desk, covers the game for the window: every result, and
the game around the results. The game's own account, `@topchicken.bsky.social`, announces each
winner in public, with the winning score, the record and figures for the period. Everything the
segment states as fact comes from those posts, through the research card. Do not rely on anything
you believe you know about the game's rules or history: use the card.

**A result is not a segment.** The segment is made of several of the following, chosen for the
window. It draws on at least three of the window's results when the window has that many.

| part | what it is | notes |
|---|---|---|
| **The results** | each winner in the window and the winning post | The winning post is read aloud exactly, by Eppy or Sibyl, with its card. Winners are named because the game names them and winning is a hero's moment (R7), subject to R10 and R11: if the winner or the post fails a check, give the numbers without the name, or leave that result out |
| **The board** | the window's winners together: who won, how often, with what scores | Every name on it won. Nobody else is named, shown or ranked: no runners-up, no near misses, no last place (R7) |
| **The record** | the all-time score to beat, who holds it, how close this window came | The gap is a real number. Small real numbers are funny |
| **Streaks and firsts** | consecutive wins, repeat winners, a first-time winner, days since the record moved | A first-time winner is a welcome as well as a result |
| **The window's numbers** | how many people posted, how many posts, as the game reports them | Aggregates, never about one person |
| **A rule** | a rule of the game, a change to it, an edge case the window threw up | Only from the game's own public statements, quoted or shown |
| **Side games** | predictions, markets or other play the community has made around it | Only if the research finds them public and current |
| **Speculation** | the show's own guesses about what happens next | See below |

**Speculation, plainly offered as speculation.** Sports coverage is half forecast, and Eppy is
allowed to guess. Three conditions keep a guess from becoming a false claim (R5, R12).

1. *It is labelled in the voice and on the screen.* He says it is a guess, and the board says
   PROJECTION or EPPY'S GUESS, not a number that could be clipped as a result.
2. *It is about the game, not about people who have not won.* Guess when the record falls, what kind
   of post wins on a slow day, whether a streak survives the weekend. Never name someone as a
   contender, as due, or as likely to lose.
3. *Its arithmetic is real and shown.* A projection starts from the card's numbers, and Eppy says how
   he got there, however silly the method.

*Illustration, constructed; the figures are placeholders.* Eppy: "Projection. This is a guess and I
am a sports desk. If every day went like the window's best day, the record falls in ⟨n⟩ days." Board:
PROJECTION · NOT A RESULT · ⟨n⟩ DAYS. Then, flat: "No day goes like the best day." The method is
spoken; the board is three short labels.

**How to make it good.**

- Find the game's story for the window in one sentence before choosing parts: a record under threat,
  a streak, a quiet spell, a first. The parts serve that story.
- Play it straight. The comedy is full broadcast gravity applied to small numbers. Eppy never winks.
- Give every board one glance-sized tag the voice does not say.
- Build it differently each week: a different lead, different parts, a different ending. Do not
  write to an idea of how the sports desk "usually" runs.
- "Chicken" is a word the engine says badly. Keep it in the caption and on the board, and off the
  punch ([voices](07-voices.md)).

**What it needs from the research.** From the games lane: every result post in the window from the
game's account, with address and exact text; for each, the winner, the score, the record and its
holder, and the period's figures; each winning post with its address, exact text, author, counts and
the R10 and R11 checks on post and author; the game's rules as publicly stated, with addresses;
computed aggregates (wins per account in the window, streaks, firsts, the gap to the record), each
with its method; any public side games.

**Length.** 60 to 90 seconds.

**How it goes wrong.** One result and a sign-off. Naming or ranking anyone who did not win. Follower
counts as status. A guess that looks like a fact. An invented figure beside a real one with no label.
A board with too much on it to take in. A winning post held on screen and never read.

**Thin windows.** If the window has no usable result, the segment can run on the record, the numbers
and a labelled guess, or it is cut. The first rule decides.

## Music

**What it is for.** A song does what a joke cannot: it carries a feeling about the window, and it
changes the texture of the episode completely. Everything the band plays is made of voices, which
is the show's medium at its most exposed.

**What it is.** One joke about a theme from the window, told as a song, in a genre the show has not
just used.

- **The theme** is a feeling, not a topic. Write it as one sentence: *This song is about ___, and it
  feels ___.* It is often the episode's spine, felt instead of stated.
- **The structural joke comes first.** A song earns its length only if its form is the joke: the way
  the genre is built does the comic work. Each genre offers its own
  ([the genre shelf](07-voices.md#the-genre-shelf)).
- **The verses name this window's specifics.** *The swap test:* put another week's stories into the
  verses. If the song still works unchanged, it is not about this window.
- **The genre** is chosen for the theme's feeling or for a pointed mismatch. Offer a first and a
  second choice: you will not be told what the show has sung, and a reviewer strikes a genre it has
  used recently.
- **Jokes live in the stops and on the screen,** not in the fine print of the lyric. Sung words are
  the least intelligible thing the engine makes.
- **It may come close to sincere, and then turns.** A song does not deliver the episode's sincere
  moment in the show's own words.
- **Real posts are not set to music** unless you are sure their author would be delighted, and then
  only exactly.

**Bones**, to be bent by the genre: two spoken lines from Larry that set the joke and throw to the
band; the genre's opening and the first statement of the theme; a second pass that escalates; a
turn; the last punch and the genre's ending with something changed; a button.

**What it needs from the research.** A theme that the window's cards support from more than one
story; three or four specifics for the verses, with their sources, so that anything named can be
credited on screen.

**Staging.** Sung lead lines are shown as lyrics as they are sung, so they count as performed. Each
verse's subject can be drawn as it is sung. The genre shows in the lights and the framing. Credit
anything real that the lyric names.

**Length.** 50 to 90 seconds.

**How it goes wrong.** Lyrics that carry the jokes. No structural joke. A genre the engine cannot
sell. A theme that is a topic. A song that would fit any week.

---

## The shelf

Other shapes a segment can take. Choose one because the material asks for it, never to fill a slot.
The shelf is a starting point: new shapes are expected, whether or not one is the episode's
[experiment](03-episode-shape.md#one-experiment-per-episode). Whichever you use, build it from this
window's material and not from an idea of how such a segment usually goes on this show.

### A performed exchange

A real public conversation, performed word for word and in order by the puppets of the people who
had it. (The constitution calls this "format 9, The Thread".)

- **Engine.** The words cannot change, so the comedy is in the cut (where it starts and where it
  stops; the last post is the punch), the delivery (a pause before a one-word reply), the staging
  (the studio shows what the conversation is about as it goes), and the house's reactions between
  posts.
- **Rules.** Every word a guest speaks is from their own post, in order. Cuts are whole posts, marked
  on screen; a post trimmed inside is marked with an ellipsis and keeps its meaning. `as` respells
  and never rewords. House characters speak only between posts, in lines that are plainly theirs,
  and never summarise. Each post's card is up while it is spoken.
- **Which conversations.** Public, in the cluster, short (up to about eight posts or a minute), with
  a build and a turn, and funny or kind on its own terms. Every participant passes the checks and
  would repost the clip. Never an argument, a correction, a callout or anyone upset; never a
  conversation with a post deleted or edited since, or under a reply or quote restriction.
- **Needs.** The whole exchange in order from the research, with authors, times, exact text, media
  described, restrictions, and every participant's checks.
- **Risk.** Choosing it for fame, not shape. Performing it with nothing staged. Reactions that turn
  into commentary on a participant.

### Other shapes

| shape | what it is | engine | needs | risk |
|---|---|---|---|---|
| **Stories at the desk** | The host takes several of the window's stories in turn, one joke each | Fact, turn, punch, picture ([joke craft](06-jokes.md)), at speed | Three to six stories, each with one concrete thing to show; any post shown is read aloud | A joke with nothing to show; setups over two lines; too many stories |
| **A demonstration** | Something a member made is shown working, in the studio's lines, credited, with the maker's own words about it performed or read aloud | The thing itself: the house characters use it, misuse it or are defeated by it | Enough detail to redraw it honestly; its address; the maker's posts about it | Describing instead of showing; mocking instead of enjoying; forgetting the credit |
| **A thing in its genre** | A project that imitates an institution (a broadcast, a league, a newspaper) is presented in the TV genre it imitates, as a credited tribute | The genre's vocabulary on the community's content, spoken by a house presenter | The project's real content and numbers; the maker's own lines; a few of the window's stories that translate | Parodying the project; inventing numbers for it; genre patter in the maker's mouth |
| **A game** | The house plays a game with a simple rule on material from the window | Pattern, then [escalation](06-jokes.md#escalation), one variable at a time | Four to six items that are all really from the window, one of which can become a picture | Items not from the window; a rule that takes longer to explain than to play |
| **The couch** | More than one guest, made exactly as the interview is, with real exchanges between the guests performed as they happened | The interview's, twice over | Each guest's exchanges with their occasions | A quarrel implied between people who did not have one |
| **A bulletin** | A house character reads a run of small items in the form of an official document: notices, release notes, minutes | Deadpan form on small social facts | Five or six items, each statable in five words, each with a turn | A list of references with no jokes |
| **On location** | A house character or guest appears "live" from the thing somebody made, on a studio monitor | The conventions of the remote link meeting the thing being shown | Something made this window that can be drawn as a place; its maker's posts | A monitor shrinks a head: keep lines short and captioned |
| **A documentary voice** | A coinage, image or habit that spread is narrated as natural history | Gravity applied to something small: where it was first seen (the first post, credited and read aloud), how it spread, how it behaves | A traceable first post and a meaning you are sure of (R15) | Explaining the joke; describe behaviour, not meaning |

### Not on the shelf

A correction to an earlier episode is not a format a writer chooses. If one is owed, the project
manager's brief says exactly what is being corrected. It is read plainly, it is short, and it is not
a joke.
