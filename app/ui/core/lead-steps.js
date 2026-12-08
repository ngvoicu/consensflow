/**
 * The leads' controls that wait for a later step of the build (`architecture/leads-contracts.md`,
 * section 6.3), each for the daemon operation it needs: until that step lands, the page draws
 * none of them, and a person can do only what the daemon can. Making a lead (`lead.add`),
 * changing what it leads and its own hands (`lead.change`), opening its window again
 * (`lead.reopen`) and its Try again now (`member.back`) are 13a's, and always drawn; another
 * harness, model or effort for it (`lead.switch`) is 11d's, and drawn since.
 *
 * The screens for every step were built together (`wt/leads-screens`); the page's suites serve
 * this file with every control on for the tests of those screens, so they stay held until their
 * steps turn them on here.
 */
export const LATER = Object.freeze({
  /** 11d: another harness, model or effort for a lead, which starts it afresh (`lead.switch`). */
  leadSwitch: true,
  /** 10c: removing a coordinator, the handover (`coordinator.leaving`, `coordinator.remove`). */
  removal: false,
  /**
   * 13b: the Leads section of a saved project's settings. New project's choice of who coordinates
   * and its draft of first leads are 23b's, and always drawn.
   */
  leadsSettings: false,
  /** 13b: a removed coordinator's History, from a task's drawer. */
  removedHistory: false,
  /** 22: the chief's window that closed by itself beside a lead, opened again (`chief.reopen`). */
  chiefReopen: true,
  /** 23b: a chief added to a project of leads (`chief.add`), from its empty place. */
  chiefAdd: true,
  /** 23b: a feature sent back by the person (`feature.reopen`). */
  featureReopen: true,
  /** 23b: a question put to the person, answered in For you (`question.answer`). */
  questionAnswer: true,
})
