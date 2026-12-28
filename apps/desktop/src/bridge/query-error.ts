import {
  validateFallbackCandidateSafeIntegers,
  type FallbackCandidate,
} from "@gecheng/shared-protocol";

/** Tauri 拒绝值和 HTTP JSON 错误体都可能是普通的 { code, message } 对象。 */
export type QueryError = Error & {
  code?: string;
  fallback?: FallbackCandidate | null;
};

export function queryError(reason: unknown): QueryError {
  if (reason instanceof Error) {
    const error = reason as QueryError;
    if (error.fallback !== undefined && error.fallback !== null) {
      validateFallbackCandidateSafeIntegers(error.fallback);
    }
    return error;
  }
  if (reason && typeof reason === "object" && "message" in reason) {
    const error = new Error(String(reason.message));
    const fields: { code?: string; fallback?: FallbackCandidate | null } = {};
    if ("code" in reason && typeof reason.code === "string") fields.code = reason.code;
    if ("fallback" in reason) {
      fields.fallback = reason.fallback as FallbackCandidate | null;
      if (fields.fallback !== null && fields.fallback !== undefined) {
        validateFallbackCandidateSafeIntegers(fields.fallback);
      }
    }
    return Object.assign(error, fields);
  }
  return new Error(typeof reason === "string" ? reason : "查询失败");
}
