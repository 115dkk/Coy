---
status: accepted (2026-12-25)
---

# A second security agent runs what it suspects

Security, the agent that comes with Coy, reads. Its rule is "do not modify files, execute payloads, or make external network calls", so what it reports is what a careful reader believes. The owner, on 2026-12-25: that is a code review with a taste of security, and reading alone is not enough.

## Decided

1. **Security Tester comes with Coy beside Security.** It settles a suspicion by running the project's own code: a test that fails while the weakness is there, the program built and run with the input in question, a fuzz or property test over a parser, a build under sanitizers, an audit of the dependencies. Security stays as it is: reading is cheap, needs no copy, and is what most questions want.
2. **A finding is confirmed only by a check that ran.** The report keeps apart what was shown, what could not be run and why, and what a check refuted. The checks that confirmed something stay in the copy as tests that fail now and pass once the fix is in.
3. **The Lead states the model, and the agent does not make one up:** how the program works, the scope, what an attacker is assumed to hold already, what is outside the model, and what must be protected. Where one of these is missing and decides a finding, the report says so.
4. **Its limits are scope and place, and nothing else.** It works on this project, in the isolated copy it was started in, and what it runs reaches nothing outside that copy. Within that it writes and runs what the check needs. It does not repair what it finds unless the brief asks; the fix is the Lead's to assign, as with Security.
5. **It is switched off until the person turns it on,** as every agent that comes with Coy.
6. **Which model does this work is said where the model is chosen,** not in what the agent is told: the safeguards of some models stop security work, and accounts that a provider has verified for it, or local models, are stopped less often. What happens after a stop is ADR 0037.

## What "isolated" means today

The Lead starts it with `isolation: worktree`: a copy of the files with a build folder of its own. The file tools write nowhere else, and every process starts inside the copy, with `COY_ISOLATION_ROOT` set to it: by that the agent knows that it is in one, and without it (or a container that the brief names) it only reads. That keeps its tests and builds out of the person's tree. It does not confine what runs: a process that has started has the person's rights on the person's machine, and is held by the same approvals, command permissions and auto mode as every other agent. A container or a virtual machine around the copy is for the person to give, and the agent says in its report where it ran. Coy has no sandbox of its own for an agent's commands yet; when it has, this agent is the first to be started in it.

## Considered

- _An agent that plays the attacker:_ one that is told to behave as an intruder would, with every right that is assumed to be lost already, against whatever it can reach. This was the owner's first form. Its instructions were not written: the safeguards of the model that writes Coy stopped them, and Coy does not ship what had to be reworded until it passed. A person can still add an agent with instructions of their own on the page Agents.
- _Making Security itself run things._ It would take the cheap, read-only audit away from everyone who has it switched on, and change an agent of upstream that later merges bring changes for.
- _A skill instead of an agent._ The work fills a context with build output and attempts, which is what an agent of its own keeps away from the Lead.
