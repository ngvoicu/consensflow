/**
 * The leads' controls that wait for a later step of the build (`architecture/leads-contracts.md`,
 * section 6.3), each for the daemon operation it needs: until that step lands, the page draws
 * none of them, and a person can do only what the daemon can. Making a lead (`lead.add`),
 * changing what it leads and its own hands (`lead.change`), opening its window again
 * (`lead.reopen`) and its Try again now (`member.back`) are 13a's, and always drawn.
 *
 * The screens for every step were built together (`wt/leads-screens`); the page's suites serve
 * this file with every control on for the tests of those screens, so they stay held until their
 * steps turn them on here.
 */
export const LATER = Object.freeze({
  /** 11d: another harness, model or effort for a lead, which starts it afresh (`lead.switch`). */
  leadSwitch: false,
  /** 10c: removing a coordinator, the handover (`coordinator.leaving`, `coordinator.remove`). */
  removal: false,
  /** 13b: the Leads section of Project settings and New project, and New project's setup. */
  leadsSettings: false,
  /** 13b: a removed coordinator's History, from a task's drawer. */
  removedHistory: false,
  /** 22: the chief's window that closed by itself beside a lead, opened again (`chief.reopen`). */
  chiefReopen: false,
  /** 23b: a chief added to a project of leads (`chief.add`). */
  chiefAdd: false,
  /** 23b: a feature sent back by the person (`feature.reopen`). */
  featureReopen: false,
  /** 23b: a question put to the person, answered in For you (`question.answer`). */
  questionAnswer: false,
})
