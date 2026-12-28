# Each agent has the plugins of its role

Date: 2026-12-25. Status: proposed.

## Why

Every plugin is offered to everyone: the agent that conducts a conversation and each agent that it starts read the same list of skills and
have the same MCP servers. With the owner's plugins that list is about 1,600 tokens for 49 skills. The list is not what costs. A skill that
is used is about 2,400 tokens in the middle and up to 10,600, and what it leads to (files read, commands run, attempts) stays in the context
of whoever used it. In the conductor that is the context that a person keeps for days.

The owner's idea: the plugins belong to the agents that do the work. The conductor keeps what it needs to conduct and hands the rest on.
Coy decides by names and roles who gets what, and the person can change it.

## Decision

1. **The unit is the plugin.** Its skills and its MCP servers go to the same agents. One plugin can go to several. A plugin that brings agents
   of its own always belongs to those.
2. **No entry means everybody**, as it was. `extensionAgents.plugins`, beside `extensionScopes` in the configuration, names for a plugin the agents
   that have it, who decided it (`coy` or `person`), and what it was decided from. An older Coy passes over it (docs/adr/0032). The project scopes (`extensionScopes`) stay,
   and both have to agree: a plugin is there if it is meant for this folder and for this agent.
3. **Its hooks go with it** (2026-12-28). They run for the agents that have the plugin and for no other. Until then they ran for every agent, for
   a rule that holds for some agents only is a hole. In use it was the other way round: the plugin of a security agent checked each command
   of all the others, and what was kept apart came back through its hooks. The owner decided that a plugin is with its agents or it is not.
   A plugin without an entry is everybody's, with its hooks, so a rule that has to hold everywhere stays without one. Coy allots no plugin
   that has nothing but hooks: only a person takes a rule from anybody. Of one with skills or servers the question names the hooks as well.
4. **What the person types always works.** `/name` in the message field loads the skill in the conversation, whoever has the plugin. It brings
   the tools of the plugin's servers along, for the rest of the conversation: a skill without its tools would not work. Its hooks run from
   then on too, for they may guard what the skill does. The list of skills stays as it was.
5. **The conductor knows who can do what.** In its list of agents each one is followed by the names of its plugins, as far as the conductor does
   not have them itself. When it calls a skill that is not its own, the answer names the agents that have it, and is no error of the kind that
   is tried again.
6. **Without agents the conductor has everything:** when delegation is switched off (Solo), in a workflow that has no agents, and wherever it has
   no `agent` tool. A conversation that is switched to Solo while it runs gets the rest as well: whoever cannot hand a task on needs what it
   takes to do it. Switched back, it goes without them again. A bot conducts its own conversation: it has what the conductor has, and what is
   given to it by its own name.
7. **Coy allots by one short question to a model,** from the names and descriptions of the skills and the roles of the agents: when a plugin is
   installed, when an update changes which skills, servers or hooks it has, and when an agent is added, for the plugins that Coy itself has allotted. What a
   person has decided is never changed by it. If the question fails, everybody has the plugin, and the page says so. Installing a
   plugin and adding an agent are a person's doing, and so is the button: they are answered by Maintainer's model or Main's, also in a new
   installation, where Maintainer is off. What an automatic update brings is background work, which costs nothing while Maintainer is off: the
   plugin stays with those who had it. A person can hand a plugin back to Coy.
8. **An allotment gives no rights.** An agent that may only read stays so, and what a plugin's server does is asked about as before. The texts
   of a plugin are data in that question: the answer may name nothing but agents that exist, and nothing in a plugin can allot, switch on or
   permit anything. An answer that names no agent that exists decides nothing.
9. **It holds from the next conversation on,** and for the next agent that is started. A conversation keeps on its header the plugins that it
   began without, and everything that lists or loads goes by that. The first draft gave the prompt cache (docs/adr/0026) as the reason: a
   changed list would have all of it read again. The code has a way around that, which the project scopes take: a changed scope is told to a
   conversation that runs in a note at its end, and its tools come and go there without a word of its start being changed. The reason that
   remains is the conversation. A conductor that has worked with a skill since the morning does not lose it because a plugin was allotted at
   noon, and what is told in a note is paid for in every conversation that is open.
10. **Plugins that are there already stay with everybody** until the person presses "Allot to agents" on the page Plugins. An update changes
    nobody's set-up by itself.

## What a person sees

- Settings, Plugins: a row "Agents that have it" on the page of each plugin, which folds out into a tick for all agents and one for each. A note
  says whether it was allotted automatically or chosen by the person. The list of plugins names them too.
- Settings, Agents: a row "Plugins" on the page of each agent, and one for the head above the list: the same table from the other side. To take
  a plugin that everybody has from one agent makes a list of the others. When the last one that is missing gets it back, it is everybody again.
- The page Plugins has one button that allots all of them, and shows what would change before it is taken over.

## Considered

- **Single skills.** Forty-nine rows times eight agents is a table that nobody keeps in order, and the skills of one plugin refer to each other.
- **The conductor without any plugin.** Some are for conducting: reviews, planning, releases, how to write to the person. The question asks for
  this by itself, "who conducts needs it".
- **Loading by need in place of allotting.** The conductor does that today: it reads one line for each skill and loads the text when it uses it.
  The text then stays in its context, which is what this is about.

## Consequences

- An agent that a plugin brings gets its tools by what its conductor has (docs/plugins.md). With the plugin no longer the conductor's, it
  would have been left without the plugin's own servers; those are added for it.
- The start of everyone who has fewer plugins is smaller by the list of skills. The tools of the servers hardly count there: their definitions
  are loaded on need, and until then a server is one line in a note.
- A conductor that does something small itself no longer has the skill for it. That is the price, and `/name` and the page are the ways out.
- A plugin that is installed while a conversation runs is there for that conversation, as before: it began before anything was said about it.
- Measured with a real core and a scripted model, the owner's nine plugins (49 skills, 61 with Coy's own) and one plugin with a server, allotted
  by hand as a model might do it (tokens by estimate, four characters each):

  | First request     | Skills | List of skills | System prompt | Tool definitions | Whole request |
  | ----------------- | ------ | -------------- | ------------- | ---------------- | ------------- |
  | Conductor, before | 61     | 1,821          | 6,783         | 17, 5,786        | 50.9 kB       |
  | Conductor, after  | 25     | 770            | 5,806         | 17, 5,786        | 47.0 kB       |
  | Agent, before     | 61     | 1,821          | 5,716         | 15, 4,730        | 42.5 kB       |
  | Agent, after      | 15     | 483            | 4,378         | 15, 4,730        | 37.1 kB       |

  That is about 1,000 tokens less for the conductor and 1,300 for the agent. The larger part, the skills that no longer load in the conductor, was
  not measured: it depends on what a model hands on.
