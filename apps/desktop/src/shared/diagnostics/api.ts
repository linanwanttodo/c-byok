import { request } from "../api";
import type { DiagnosticsReportDetail, DiagnosticsReportSummary } from "./types";

export function listDiagnosticsReports(): Promise<DiagnosticsReportSummary[]> {
  return request<DiagnosticsReportSummary[]>("/diagnostics/reports");
}

export function getDiagnosticsReport(reportId: string): Promise<DiagnosticsReportDetail> {
  return request<DiagnosticsReportDetail>(`/diagnostics/reports/${encodeURIComponent(reportId)}`);
}

export function dismissDiagnosticsReport(reportId: string): Promise<void> {
  return request<void>(`/diagnostics/reports/${encodeURIComponent(reportId)}/dismiss`, {
    method: "POST",
  });
}
