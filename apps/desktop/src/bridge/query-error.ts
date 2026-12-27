/** Tauri 拒绝值和 HTTP JSON 错误体都可能是普通的 { code, message } 对象。 */
export function queryError(reason: unknown): Error {
  if (reason instanceof Error) return reason;
  if (reason && typeof reason === "object" && "message" in reason) {
    const error = new Error(String(reason.message));
    if ("code" in reason && typeof reason.code === "string") {
      return Object.assign(error, { code: reason.code });
    }
    return error;
  }
  return new Error(typeof reason === "string" ? reason : "电力查询失败");
}
