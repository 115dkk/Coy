# Models and delegation

## Model picks

Use only models and effort levels `list_models` offers for signed-in providers.
Compare tiers within each provider. Prefer a subscription; use an API key only
if no subscription fits. Never show ids or file names.

- Lead, Heavy Worker and Front Worker: best coding model, or one tier down if
  usage is tight. Medium effort except Heavy Worker (high).
- Worker and Writer: middle tier, medium effort.
- Reviewer: high effort. Advisor: highest available. If possible use another
  provider than Lead and Heavy Worker. Explain in one line that a different
  model family can catch what the first missed.
- Web Search: fast model, low effort. Maintainer: cheapest fast model, lowest effort.
- Explore searches code for Lead in parallel sessions. Use a fast model at low
  effort. If only the cheapest tier is available, leave it off: those models
  missed key locations in Coy's tests.

## Delegation and roster

Ask once whether the user wants one model or parallel help. Solo saves usage
on any plan and a strong model can do nearly as well alone. Delegation spends
more for speed. Suggest by the Lead provider's `plan` in `status providers`;
preference wins. If unclear, ask; if unknown, suggest Focused.

- Solo (`none`): no delegated agents. No subscription or free plan (including
  Google `free-tier`).
- Focused (`focused`): Worker and Reviewer. Claude Pro, ChatGPT Go or Plus,
  Google `standard-tier` or `legacy-tier`.
- Balanced (`balanced`): add Heavy Worker and Advisor. Team, business,
  enterprise or Google `g1-pro-tier`.
- Swarm (`swarm`): add Writer and Front Worker to Balanced. Claude Max,
  ChatGPT `prolite`, `pro` or `promax`, Google `g1-ultra-tier`.

For Solo or Focused, offer lean review: Lead reviews, Reviewer stays off and
Advisor helps only when stuck. In Balanced or Swarm, use Advisor for occasional
second opinions at key decisions.

Confirm once. `set_orchestration_mode` does not switch agents on or off.
Include Maintainer and Web Search in every recommendation. Use `set_agent_route`
with `route.disabled` false for accepted agents and true for the rest. Set the
Web Search model separately with `set_web_search_route`. Tell the user they can
ask to change mode later or turn on more agents in Agents.
