# A meeting's project is learnt from the collection's past meetings

**Verdict.** The fields' model is given the collection's latest 40 rows
with the meeting (title, selects, texts cut to 200 characters), as the
person filed them and corrected them by hand, and leaves a project it
cannot tell empty instead of guessing a catch-all option. logbook still
knows no projects: what it learns is in the person's collection.

## What went wrong

Given only the options' names ("CETENA", "Accenture", "Interno"…), the
model could not tell a project the meeting does not name. In the
collection of December 2026, meetings about ships of a project (Viking,
Vela, NCL), or a daily with that project's team under a generic title,
went to "Interno", which had become the fallback for any meeting not
recognised: wrong, and hidden among the meetings rightly internal.

## Why past meetings, not a list of synonyms

A list of words per project in the settings ("Viking, NCL → CETENA") is
deterministic, but it is kept by hand, in each person's settings, and
misses the people and the subjects no one thought to write down. The
rows already say how the person files meetings, people and subjects
included, and every correction made in brainy becomes an example
without a setting to change. Synonyms stay possible on top, for names a
model cannot guess.

## Cost

One brainy query per meeting (41 rows), once, after the report; some
4 000 tokens more in the fields' request. Nothing per sample or per
session, nothing on the live path. The rows are the current year's
collection only: at a year's first meetings there are few examples.
