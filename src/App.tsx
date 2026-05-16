import MainApp from './components/main-app'
import { ThemeProvider } from './lib/theme-context'

export default function App() {
  return (
    <ThemeProvider>
      <MainApp />
    </ThemeProvider>
  )
}
