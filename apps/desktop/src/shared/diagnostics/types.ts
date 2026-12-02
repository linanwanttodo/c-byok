export type DiagnosticsSeverity = "warning" | "error" | "fatal";

export interface DiagnosticsReportSummary {
  reportId: string;
  code: string;
  severity: DiagnosticsSeverity;
  summary: string;
  occurrences: number;
  firstSeen: string;
  lastSeen: string;
  dismissed: boolean;
}

export interface DiagnosticsReportDetail {
  summary: DiagnosticsReportSummary;
  issueBody: string;
  issueUrl: string;
  diagnosticJson: unknown;
}
