/** 便签纸色板：独立成无依赖模块，便于纯逻辑与单测引用。 */
export const NOTE_COLORS = {
  yellow: { label: "奶油黄", paper: "#fff8dd", ink: "#423a26", dot: "#e4bc6d" },
  pink: { label: "浅玫瑰", paper: "#fbeae8", ink: "#493434", dot: "#d9a2a0" },
  blue: { label: "雾蓝", paper: "#eaf2f5", ink: "#304550", dot: "#94b9c8" },
  green: { label: "鼠尾草", paper: "#eaf2e8", ink: "#30483a", dot: "#9bbfa1" },
  purple: { label: "灰紫", paper: "#f0edf5", ink: "#403b50", dot: "#b6a8cb" },
} as const

export type NoteColor = keyof typeof NOTE_COLORS

export const noteColor = (value: string) => NOTE_COLORS[value as NoteColor] ?? NOTE_COLORS.yellow
