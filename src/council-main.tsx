import React from "react"
import ReactDOM from "react-dom/client"
import CouncilApp from "./council-app"
import { ThemeProvider } from "./lib/theme-context"
import "./index.css"

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ThemeProvider>
      <CouncilApp />
    </ThemeProvider>
  </React.StrictMode>,
)
