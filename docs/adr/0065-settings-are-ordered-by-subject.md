---
status: accepted (2027-01-01)
---

# The settings are ordered by subject, and General is not where things go that have no place yet

The page General had grown to sixteen groups. Each new one had gone there because no other page was nearer: the context size, compaction and the prompt cache, the page tab with its engine and its cookies, the sign-ins from Firefox, the person's own browsers, dictation, the shell, the sessions and the folders of tasks. The name of the page said nothing of any of them. The owner asked for the groups about the context and about the browsers to have pages of their own, and for General not to be used as a helper file that takes whatever is left.

## Decisions

1. **A setting stands on the page of its subject.** Which module of the code it belongs to, and when it was added, do not count.
2. **General holds what belongs to the person or to the program as a whole:** what Coy knows of the person, keeping the computer awake, closing the window, the command `coy` in a terminal, bringing conversations over from other apps, and the proxy. A new setting goes there only when that is what it is.
3. **A subject that gets a second group gets a page.** A first group stands on the page that is nearest to it until then.
4. **A page with nothing on it is not in the list.** Browser is missing where Coy can show no websites and the core knows no browsers of the person.
5. **The list has five blocks, apart by a gap and without headings:** the program and the person, the models, what a model works with, what an agent may do and with what, and the data of it all with the page about Coy.
6. **The phone has the same pages in the same order, without those whose settings the core does not know.** A test holds its list against the desktop's.

## What moved

| From General                                                                       | To                                      |
| ---------------------------------------------------------------------------------- | --------------------------------------- |
| Context size, Compaction, Prompt cache                                             | Context                                 |
| Page tab, sign-ins from Firefox, the person's own browsers                         | Browser                                 |
| Dictation                                                                          | Dictation                               |
| Running commands (the shell)                                                       | Commands, which was Command permissions |
| Sessions, Task folders                                                             | Storage                                 |
| Message list                                                                       | Appearance                              |
| On the phone: what happens when a model is stopped, going on when the limit resets | Agents                                  |

The targets of the tool `setup` keep their names. `contextsettings` and `browser` are new, and `dictation` leads to a page.

## Considered

- **Headings inside General.** They order a long page, but the list beside it still says nothing of what is there, and the next group would go there as well.
- **A page "Advanced".** It would be the same drawer with another name.
- **Headings over the blocks.** A low window already has to scroll the list, and five more lines make it longer.
