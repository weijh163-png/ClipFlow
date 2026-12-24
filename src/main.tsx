import React from "react"
import ReactDOM from "react-dom/client"
import App, { AuxiliaryWindow } from "./App"
import { ThemeProvider } from "./lib/theme-context"
import "./index.css"
import "./finance-motion.css"

const root = document.getElementById("root")!
const params = new URLSearchParams(window.location.search)
const windowType = params.get("window")
const render = (view: React.ReactNode) => {
  ReactDOM.createRoot(root).render(<React.StrictMode>{view}</React.StrictMode>)
}

// AI 回复窗口复用主入口，按查询参数切换渲染：独立入口页在打包后不可靠，不再使用
if (windowType === "ai-reply") {
  const report = (message: string) => {
    root.innerHTML = `<div style="padding:16px;font:12px/1.7 system-ui,'Microsoft YaHei';color:#b3261e;white-space:pre-wrap;word-break:break-all">AI 回复窗口加载失败：\n${message}</div>`
  }
  window.addEventListener("error", event => report(String(event.message ?? event.error ?? "未知错误")))
  window.addEventListener("unhandledrejection", event => {
    const reason = (event as PromiseRejectionEvent).reason
    report(String(reason?.message ?? reason ?? "未知错误"))
  })
  void import("./ai-reply-app").then(({ default: AiReplyApp }) => {
    render(<ThemeProvider><AiReplyApp /></ThemeProvider>)
  }).catch(error => report(String(error?.message ?? error)))
} else if (params.has("quick-access") || windowType === "ai-news") {
  render(<AuxiliaryWindow params={params} />)
} else {
  // Keep the HTML fallback until the first React render can include the task controls.
  void import("./components/main-app").then(({ default: MainApp }) => {
    render(<App MainApp={MainApp} />)
  }).catch(error => {
    console.error("主界面加载失败", error)
    const message = document.createElement("p")
    message.setAttribute("role", "alert")
    message.textContent = "主界面加载失败，请重新打开财务小秘书。"
    root.replaceChildren(message)
  })
}
