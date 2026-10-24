import React from "react"
import ReactDOM from "react-dom/client"
import NoteApp from "./note-app"
import { ThemeProvider } from "./lib/theme-context"
import "./index.css"

ReactDOM.createRoot(document.getElementById("root")!).render(<React.StrictMode><ThemeProvider><NoteApp /></ThemeProvider></React.StrictMode>)
