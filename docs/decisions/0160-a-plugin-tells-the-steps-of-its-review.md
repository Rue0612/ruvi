# 0160. A plugin can tell the steps of its review

Accepted, 2027-01-01

**Decision:** `ui/flow/open` and `ui/flow/update` take optional `paths`: "When" something happens, "Then" these steps, each about some of the nodes that the map already has. A review then shows as an explained pull request does ([0093](./0093-explanations-follow-the-path-of-the-code.md)).
- **Only another look at the same nodes.** A step has a title and ids. What it says once selected, and the warnings at the end of its row, are those of its nodes, so a step can't leave out `no test`. The targets, the answers, Ruvi's marks and the question at the end stay with the nodes and the review, so nothing gets easier to accept: a change is accepted only by a yes of its own, after all of it was on the screen.
- **It can't hide a change.** Each node shows once. What no step has goes to `Not explained`, and `y` goes there too before the review can end without a question. Only Ruvi can make a group with that name. What is no change, such as a check, is under the plugin's own group and counts no answers.
- **Ruvi's own words stay over the map:** nothing changes until you finish, and how many files that wait can run on their own.
- **`s` switches to the groups and back,** as for a pull request, and `review_map` says which comes first. A switch answers nothing.
- **Steps often come late,** because an agent writes them while the map is open. They show by themselves only on a map where the user did nothing yet. Otherwise they wait for `s`, so that nothing moves under the reader.

**Why:** Rue reads pull requests this way and wants one way to read both. The plugin already sends the nodes, so words over them are enough.

**Cost:** two looks to keep for a review's map. A plugin that sends no `paths` notices nothing.

**Limits:** 16 paths and 64 steps. `If …` leaves only from the step above it, and a path doesn't say where it joins another.

**Rejected:**
- Nodes that are steps, with several targets each: each answer would cover more code, and every place that asks "which node owns this change" would need a second rule.
- Let the plugin send the map in both looks: twice the nodes, and two sets of answers to keep the same.
- Switch as soon as the steps come: the map would change under somebody who reads it.
