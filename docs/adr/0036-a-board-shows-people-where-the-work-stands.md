---
status: step 1 accepted (2026-12-25), the rest proposed until the owner has used it
---

# A board shows people where the work stands

The owner's idea of 2026-12-25: agents keep a list of their work, and it helps them very much not to forget. People cannot see from it how far the work is, on a phone least of all. The whiteboard of [Werkschaft](https://github.com/kang-sw/werkschaft) (Apache-2.0) answers that with a board that agent and person share. Only this idea is taken, not its screens and not its protocol.

## What there is

- **Steps** (`todo`): at most twelve for the request in hand. The session's record holds them, they come back after a compaction, every agent has its own, and each change goes to the clients (`thread/todo/updated`). No screen of Coy shows them. Upstream's desktop did, in one place with the goal.
- **Goal** (`goal`): one sentence that the agent works towards by itself, turn after turn, until it is reached or its time is up. The desktop has a strip for it above the composer, and the steps go along in what the agent is reminded of.
- **What the person has asked for beyond the request in hand** stands only in the conversation. After a compaction it is what the summary kept of it.
- On 2026-12-24 upstream made the list smaller: it holds one request, no later work and no ideas, and the reminder that came back every few calls is gone, because Claude models took it for text from outside and kept mentioning it. Whatever comes here must not bring that back.
- Werkschaft's board has topics with a state (discussing, researching, implementing, to be confirmed), decisions with numbers that wait for the person, a log of one line per milestone, and documents. An agent writes it apart from its own list, in a markup whose manual has 12,000 characters.

## Decided now: the steps are seen

1. **One source.** People see what the agent keeps for itself anyway. No agent writes the same thing twice, once for itself and once for people, and no prompt grows.
2. **One strip above the composer**, not two. With a goal it is the goal's, and says beside it how many steps are done and which is in hand. Without one it has the step in hand and the count. Without either there is none.
3. **It opens the steps:** the one in hand first in ink, what is left below it, what is done folded with its count, a dropped one never told as done, and the line that the agent left with each. The agents that work at the same time stand there with their own count and step.
4. **The phone has the same strip and the same list,** and its list of conversations says of each that works how far it is. So does the desktop's.
5. **It rests when nothing works.** A list with open steps in a session that has stopped says that it has stopped, and does not look as if somebody were at it. A finished list goes with the next request.

## Proposed: requests above steps

What the person has asked for, each in one line, from when they say it until it is done or taken back, across turns and compactions: the word for it is **request** ("요청"). It is not "task": the core's `task` is background work, and on Coy's screens "작업" is a conversation. It is not the goal either: a goal is one, and the agent drives itself to it, while of requests there are many and most wait.

- The head keeps them in a list of their own, without the limit of twelve. The steps are those of the request in hand and stay as they are.
- Four states, in the words of the person: needs you, in progress, next, done. "Needs you" follows from an open question or approval, and is not something that an agent sets.
- The core puts the open ones into the note after a compaction, and nowhere else by itself.
- The tool and its rule stay below 400 tokens in the head's requests. To be measured before it ships.
- Whether people write on it too (add, reword, take off), and how the agent hears of it without a reminder that comes back, is to be decided when there is something to try.

Not taken from the other board: documents and mockups on it, a queue of decisions apart from the questions that Coy has, states for discussing and researching, and columns to drag cards between.
