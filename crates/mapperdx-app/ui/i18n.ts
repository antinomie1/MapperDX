import { addTranslations, setLocale, t as nshT } from "nsh/i18n";
import { enUS } from "./locales/en_US";
import { zhCN } from "./locales/zh_CN";

let initialized = false;

export function initI18n(locale: string): void {
  if (!initialized) {
    addTranslations({
      "zh-CN": zhCN,
      "en-US": enUS,
    });
    initialized = true;
  }
  applyLocale(locale);
}

export function applyLocale(locale: string): void {
  const normalized = locale.toLowerCase().startsWith("en") ? "en-US" : "zh-CN";
  setLocale(normalized);
}

export function t(key: string, params?: Record<string, string | number>): string {
  if (!params) {
    return nshT(key);
  }
  const strParams: Record<string, string> = {};
  for (const k of Object.keys(params)) {
    strParams[k] = String(params[k]);
  }
  return nshT(key, strParams);
}
