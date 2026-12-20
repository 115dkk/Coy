// Doctest selection and the legs named by reviewed skip replacements.
import { readFileSync } from 'node:fs';

import { PRODUCERS } from './evidence.mjs';

export const PLAN = new URL('./plan.json', import.meta.url);
const OSES = new Set(['linux', 'windows']);

export function loadPlan(path = PLAN) {
  const plan = JSON.parse(readFileSync(path, 'utf8'));
  const problems = planProblems(plan);
  if (problems.length) throw new Error(`the coverage plan is invalid:\n${problems.join('\n')}`);
  return plan;
}

const LEG_FIELDS = new Set(['id', 'os', 'workflow', 'job', 'slots']);
const SLOT_FIELDS = new Set(['id', 'producer', 'parent']);

/**
 * The obligation a plan reference names: `<leg>#<slot>`. A bare leg id stands for its one slot; a leg with several slots must be named
 * with the slot, so a result is credited to the invocation that was meant to produce it and never to a sibling or a child.
 * @returns {string} the canonical `<leg>#<slot>`
 */
export function obligationOf(plan, ref) {
  const [legId, slot, extra] = String(ref).split('#');
  const leg = (plan.legs ?? []).find((entry) => entry.id === legId);
  if (!leg || extra !== undefined) throw new Error(`names the undeclared leg ${legId}`);
  const slots = (leg.slots ?? []).map((entry) => entry.id);
  if (slot === undefined) {
    if (slots.length !== 1)
      throw new Error(`names the leg ${legId}, which has the slots ${slots.join(', ')}: name one (${legId}#<slot>)`);
    return `${legId}#${slots[0]}`;
  }
  if (!slots.includes(slot)) throw new Error(`names the slot ${slot}, which ${legId} does not declare`);
  return `${legId}#${slot}`;
}

function slotProblems(leg, slots, problems) {
  const ids = slots.map((slot) => slot?.id);
  if (slots.length === 0 || new Set(ids).size !== ids.length || ids.some((id) => typeof id !== 'string' || !id))
    problems.push(`leg ${leg.id} needs distinct named slots`);
  for (const slot of slots) {
    for (const field of Object.keys(slot ?? {}))
      if (!SLOT_FIELDS.has(field)) problems.push(`leg ${leg.id} slot ${slot.id} has the unknown field ${field}`);
    if (!PRODUCERS.has(slot?.producer))
      problems.push(`leg ${leg.id} slot ${slot?.id} needs its producer (${[...PRODUCERS].join(', ')})`);
    if (slot?.parent === undefined) continue;
    if (slot.parent === slot.id) problems.push(`leg ${leg.id} slot ${slot.id} names itself as its parent`);
    else if (!ids.includes(slot.parent))
      problems.push(`leg ${leg.id} slot ${slot.id} names the parent ${slot.parent}, which the leg does not declare`);
    // the parent chain ends in a top-level slot
    const seen = new Set([slot.id]);
    for (
      let at = slots.find((entry) => entry.id === slot.parent);
      at?.parent !== undefined;
      at = slots.find((entry) => entry.id === at.parent)
    ) {
      if (seen.has(at.id)) {
        problems.push(`leg ${leg.id} slot ${slot.id} has a parent cycle`);
        break;
      }
      seen.add(at.id);
    }
  }
}

function legProblems(plan, problems) {
  const legIds = new Set();
  for (const leg of plan.legs ?? []) {
    if (!leg.id || !OSES.has(leg.os) || !leg.workflow || !leg.job)
      problems.push(`leg ${JSON.stringify(leg.id)} needs an id, an os, a workflow and a job`);
    for (const field of Object.keys(leg))
      if (!LEG_FIELDS.has(field))
        problems.push(
          `leg ${leg.id} has the unknown field ${field} (a leg has a producer for every slot; there is no pending form)`
        );
    if (legIds.has(leg.id)) problems.push(`leg ${leg.id} is declared twice`);
    legIds.add(leg.id);
    slotProblems(leg, Array.isArray(leg.slots) ? leg.slots : [], problems);
  }
}

export function planProblems(plan) {
  const problems = [];
  if (plan.v !== 1) problems.push('plan.v must be 1');
  legProblems(plan, problems);
  for (const entry of plan.rust?.doctests ?? []) {
    if (!entry.manifestDir) problems.push('doctest needs a manifest directory');
    for (const clause of entry.requires) for (const ref of clause.anyOf) obligationOf(plan, ref);
  }
  return problems;
}
