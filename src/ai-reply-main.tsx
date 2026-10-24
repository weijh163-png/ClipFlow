import React from "react"
import ReactDOM from "react-dom/client"
import AiReplyApp from "./ai-reply-app"
import { ThemeProvider } from "./lib/theme-context"
import "./index.css"

ReactDOM.createRoot(document.getElementById("root")!).render(<React.StrictMode><ThemeProvider><AiReplyApp /></ThemeProvider></React.StrictMode>)
