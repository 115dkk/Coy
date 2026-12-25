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
3. **Hooks are not part of it.** They are rules, and a rule that holds for some agents only is a hole. They run for every agent for as long as
   the plugin is on.
4. **What the person types always works.** `/name` in the message field loads the skill in the conversation, whoever has the plugin.
5. **The conductor knows who can do what.** In its list of agents each one is followed by the names of its plugins. When it calls a skill that
   is not its own, the answer names the agents that have it, and is no error of the kind that is tried again.
6. **Without agents the conductor has everything:** when delegation is switched off, or in a workflow that has no agents.
7. **Coy allots by one short question to a model,** from the names and descriptions of the skills and the roles of the agents: when a plugin is
   installed, when an update changes which skills it has, and when an agent is added, for the plugins that Coy itself has allotted. What a
   person has decided is never changed by it. If the question fails, everybody has the plugin, and the page says so.
8. **An allotment gives no rights.** An agent that may only read stays so, and what a plugin's server does is asked about as before. The texts
   of a plugin are data in that question: the answer may name nothing but agents that exist, and nothing in a plugin can allot, switch on or
   permit anything.
9. **It holds from the next conversation on,** and for the next agent that is started. The start of a conversation that runs is in the prompt
   cache (docs/adr/0026), and a changed list would have all of it read again.
10. **Plugins that are there already stay with everybody** until the person presses "Allot to agents" on the page Plugins. An update changes
    nobody's set-up by itself.

## What a person sees

- Settings, Plugins: a row "Agents" on the page of each plugin, with those that have it, and a menu in which each can be switched. A note says
  whether Coy or the person has decided it.
- Settings, Agents: a row "Plugins" on the page of each agent: the same table from the other side.
- The page Plugins has one button that allots all of them, and shows what would change before it is taken over.

## Considered

- **Single skills.** Forty-nine rows times eight agents is a table that nobody keeps in order, and the skills of one plugin refer to each other.
- **The conductor without any plugin.** Some are for conducting: reviews, planning, releases, how to write to the person. The question asks for
  this by itself, "who conducts needs it".
- **Loading by need in place of allotting.** The conductor does that today: it reads one line for each skill and loads the text when it uses it.
  The text then stays in its context, which is what this is about.

## Consequences

- The start of every agent that has fewer plugins is smaller, by the list and by the descriptions of the servers' tools.
- A conductor that does something small itself no longer has the skill for it. That is the price, and `/name` and the page are the ways out.
- Measured afterwards on the owner's plugins: tokens at the start of the conductor and of each agent, before and after.
