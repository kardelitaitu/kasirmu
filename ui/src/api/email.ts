/**
 * Email report API — send test reports and manage report schedules.
 *
 * Specta migration: ReportScheduleConfig is generated from Rust
 * (generated/desktop.ts; desktop-only doors, snake_case wire).
 */

import { commands } from './generated/desktop';
import type { ReportScheduleConfig as GeneratedReportScheduleConfig } from './generated/desktop';

/** Report schedule configuration persisted in settings (generated). */
export type ReportScheduleConfig = GeneratedReportScheduleConfig;

/** Send a test report email using the currently configured SMTP settings. Requires SETTINGS_EDIT. */
export async function sendTestReport(sessionToken: string): Promise<string> {
  return commands.sendTestReport(sessionToken);
}

/** Get the current report schedule configuration. */
export async function getReportSchedule(): Promise<ReportScheduleConfig> {
  return commands.getReportSchedule();
}

/**
 * Get the report schedule resolved from a session token. ADR #7.
 *
 * get_report_schedule_scoped enforces permissions::REPORTS_SCHEDULE before
 * delegating; the unscoped command checks nothing. The write half of this pair already required a
 * token -- saveReportSchedule below -- so the read was the outlier: a session without
 * REPORTS_SCHEDULE could see the schedule it was not allowed to change.
 */
export async function getReportScheduleScoped(
  sessionToken: string,
): Promise<ReportScheduleConfig> {
  return commands.getReportScheduleScoped(sessionToken);
}

/** Save the report schedule configuration. Requires SETTINGS_EDIT. */
export async function saveReportSchedule(sessionToken: string, config: ReportScheduleConfig): Promise<void> {
  await commands.saveReportSchedule(sessionToken, config);
}
