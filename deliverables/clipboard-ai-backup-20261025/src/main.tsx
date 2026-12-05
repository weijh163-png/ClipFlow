import React from "react"
import ReactDOM from "react-dom/client"
import App from "./App"
import { ThemeProvider } from "./lib/theme-context"
import "./index.css"
import "./finance-motion.css"

const root = document.getElementById("root")!

// AI 回复窗口复用主入口，按查询参数切换，避免多一个独立入口页面
if (new URLSearchParams(window.location.search).get("window") === "ai-reply") {
  const report = async (message: string) => {
    root.innerHTML = `<div style="padding:16px;font:12px/1.7 system-ui,'Microsoft YaHei';color:#b3261e;white-space:pre-wrap;word-break:break-all">AI 回复窗口加载失败：\n${message}</div>`
    try {
      const { writeTextFile } = await import("@tauri-apps/plugin-fs")
      const { appDataDir } = await import("@tauri-apps/api/path")
      await writeTextFile(`${await appDataDir()}ai-reply-error.log`, `[${new Date().toISOString()}] ${message}\n`, { append: true })
    } catch { /* 诊断日志失败不影响主流程 */ }
  }
  window.addEventListener("error", event => { void report(String(event.message ?? event.error ?? "未知错误")) })
  window.addEventListener("unhandledrejection", event => {
    const reason = (event as PromiseRejectionEvent).reason
    void report(String(reason?.message ?? reason ?? "未知错误"))
  })
  void import("./ai-reply-app").then(({ default: AiReplyApp }) => {
    ReactDOM.createRoot(root).render(<React.StrictMode><ThemeProvider><AiReplyApp /></ThemeProvider></React.StrictMode>)
  }).catch(error => { void report(String(error?.message ?? error)) })
} else {
  ReactDOM.createRoot(root!).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  )
}
