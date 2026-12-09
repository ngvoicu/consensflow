/**
 * The leads' controls that waited for a later step of the build (`architecture/leads-contracts.md`,
 * section 6.3), each for the daemon operation it needs: until its step landed, the page drew
 * none of them, and a person could do only what the daemon could. Making a lead (`lead.add`),
 * changing what it leads and its own hands (`lead.change`), opening its window again
 * (`lead.reopen`) and its Try again now (`member.back`) are 13a's, and always drawn; another
 * harness, model or effort for it (`lead.switch`) is 11d's, and drawn since.
 *
 * Since step 13b every control here is on: the page's suites test each screen with this file as
 * it ships.
 */
export const LATER = Object.freeze({
  /** 11d: another harness, model or effort for a lead, which starts it afresh (`lead.switch`). */
  leadSwitch: true,
  /** 10c: removing a coordinator, the handover (`coordinator.leaving`, `coordinator.remove`). */
  removal: true,
  /**
   * 13b: the Leads section of a saved project's settings, the chief's Remove with it. New
   * project's choice of who coordinates and its draft of first leads are 23b's, and always drawn.
   */
  leadsSettings: true,
  /** 13b: a removed coordinator's History, a lead's or a retired chief's, from a task's drawer. */
  removedHistory: true,
  /** 22: the chief's window that closed by itself beside a lead, opened again (`chief.reopen`). */
  chiefReopen: true,
  /** 23b: a chief added to a project of leads (`chief.add`), from its empty place. */
  chiefAdd: true,
  /** 23b: a feature sent back by the person (`feature.reopen`). */
  featureReopen: true,
  /** 23b: a question put to the person, answered in For you (`question.answer`). */
  questionAnswer: true,
})
