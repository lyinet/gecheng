export function validateFreeQuestion<T extends { mode: string; answer: string; city_epoch: number }>(
  response: T,
): T {
  if (
    !response ||
    (response.mode !== "local_rules" && response.mode !== "remote_llm") ||
    typeof response.answer !== "string" ||
    !Number.isSafeInteger(response.city_epoch) ||
    response.city_epoch < 0 ||
    response.city_epoch > 0xffff_ffff
  ) {
    throw new Error("顾问自由提问响应格式不合法");
  }
  return response;
}
