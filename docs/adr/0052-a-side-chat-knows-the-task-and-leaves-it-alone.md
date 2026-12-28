---
status: accepted (2026-12-28)
---

# A side chat knows the task and leaves it alone

The owner asked for a light conversation beside a task: with an AI that knows the task's context, that can only talk, and that does not touch the main conversation. It has to cost little, and it has to work on the phone. The core has had a question like that since Mixdog (`thread/askSide`, the terminal's `/btw`): one question, one answer, nothing kept, and no screen of Coy's shows it.

## Decisions

1. **The side chat lives in the core, one for each conversation,** in a file of its own beside the goals. Desktop and phone show the same one. Elsewhere it lives in one client, which is why it is missing on phones and is lost with a connection.
2. **It answers with a small model** of the provider that the conversation uses, unless the person chooses another one. The choice is made in the side chat and holds for all conversations, like the effort that was chosen last. Whoever wants depth picks the conversation's own model there, and the side chat says how much a question sends. Tried with a small model over the record of a real task of 50,000 tokens: 13 of 14 questions about what was done, where, why and how far were answered rightly in 2 to 10 seconds, and it said what the record does not hold. Asked to judge a design it missed the weakness that a strong model found, and it once answered in another language. So the language is named in its instructions.
3. **It reads a record that only grows.** The first question carries the conversation: every word of the person and of the agent, and each tool call as a short record whose length depends on that call alone, never on how old it is. Each later question carries only what has happened since. So what was sent before stays the same byte for byte, and the provider's cache holds. What still changes while the main agent works comes into it only when it is final.
4. **What goes on now stands beside each question.** An instruction that has no answer yet and a command that still runs are not final, so the record does not have them, and "what is it doing?" had no answer in the first trial. They are given with the question, cut like the rest, and stay with it. They come again in the record later.
5. **It has a size.** What is sent stays below the size at which the small models become dearer. The records of the oldest tool calls go first, and the text says so. When the main conversation is compacted, rewound or edited, the next question begins with a new transcript, and the exchanges stay.
6. **It has no tools, and says what it cannot do.** None are sent, so nothing can run. Its instructions tell it that the main agent works on by itself, and to say when something has to be looked up there.
7. **Values that the session keeps secret are masked** before the transcript leaves for it. The small model may belong to another provider than the one that has seen them.
8. **It never changes the main conversation:** no row, no compaction, no route, no cache. It runs while a turn runs, and on a conversation that nobody has loaded.
9. **An answer goes to the main conversation by the person's hand.** The button puts it into the field for the next message, and the person sends it or does not.
10. **On the phone it is a call of its own,** never a word in a message. Where a client sends a command as text, a phone that does not know it tells the main agent instead.

## Later

- The conversation's own model by the main conversation's warm cache (`thread/askSide` with the exchanges in it): cheaper than the record for a long conversation, as long as the cache is there. It must not compact the conversation, as the terminal's command does today when the cache has gone, and the side chat has to say beforehand what a cold cache costs.
- Several side chats for one conversation.

## Tried

With a real small model through the core, over a record of 20,000 tokens (2026-12-28): the third question sent 138 tokens anew and read 20,550 from the cache, the fourth 63 and 20,685, and each was answered in one and a half to four seconds. The second question found nothing in the cache, as the second request of the main conversation did. The trial went through a program that gives the first request of a conversation another session than the later ones.

Not tried yet: the sign-ins of ChatGPT and Claude directly, and a small model of Claude's.
