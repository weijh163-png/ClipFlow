import { useEffect, useRef, useState, useCallback } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { invoke } from "@tauri-apps/api/core";
import { loadClipboard, type ClipboardItem } from "./lib/db";

type TabKey = "clipboard" | "snippets";

const HOVER_DELAY = 500;
const MAX_ITEMS = 500;

function formatTime(dateStr: number): string {
  const date = new Date(dateStr);
  const month = date.getMonth() + 1;
  const day = date.getDate();
  const hours = date.getHours().toString().padStart(2, "0");
  const minutes = date.getMinutes().toString().padStart(2, "0");
  return `${month}/${day} ${hours}:${minutes}`;
}

export default function RadialMenu() {
  const [visible, setVisible] = useState(false);
  const [activeTab, setActiveTab] = useState<TabKey>("clipboard");
  const [selectedItemId, setSelectedItemId] = useState<string | null>(null);
  const [clipboardItems, setClipboardItems] = useState<ClipboardItem[]>([]);
  const [searchQuery, setSearchQuery] = useState("");

  const isRightDownRef = useRef(false);
  const visibleRef = useRef(false);
  const showTimestampRef = useRef(0);
  const selectedItemIdRef = useRef<string | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  useEffect(() => { visibleRef.current = visible; }, [visible]);
  useEffect(() => { selectedItemIdRef.current = selectedItemId; }, [selectedItemId]);

  const refreshData = useCallback(async () => {
    try {
      const items = await loadClipboard();
      setClipboardItems(items);
    } catch (e) {
      console.error("[RadialMenu] Failed to load clipboard:", e);
    }
  }, []);

  useEffect(() => {
    refreshData();
    const interval = setInterval(refreshData, 5000);
    return () => clearInterval(interval);
  }, [refreshData]);

  const resetState = useCallback(() => {
    isRightDownRef.current = false;
    visibleRef.current = false;
    setVisible(false);
    setSelectedItemId(null);
    selectedItemIdRef.current = null;
    setSearchQuery("");
  }, []);

  const updateHoverFromPoint = useCallback((cssX: number, cssY: number) => {
    const el = document.elementFromPoint(cssX, cssY);
    if (!el) {
      selectedItemIdRef.current = null;
      setSelectedItemId(null);
      return;
    }
    const itemEl = (el as HTMLElement).closest("[data-radial-item-id]");
    if (itemEl) {
      const id = itemEl.getAttribute("data-radial-item-id");
      selectedItemIdRef.current = id;
      setSelectedItemId(id);
    } else {
      selectedItemIdRef.current = null;
      setSelectedItemId(null);
    }
  }, []);

  useEffect(() => {
    const setup = async () => {
      const unDown = await listen<{ x: number; y: number; theme: string }>("radial-menu-down", () => {
        isRightDownRef.current = true;
        showTimestampRef.current = Date.now();
        visibleRef.current = true;
        setVisible(true);
        refreshData();
        setTimeout(() => { searchRef.current?.focus(); }, 100);
      });

      const unMove = await listen<{ x: number; y: number }>("radial-menu-move", (e) => {
        if (!isRightDownRef.current) return;
        if (!visibleRef.current) {
          showTimestampRef.current = Date.now();
          visibleRef.current = true;
          setVisible(true);
        }
        updateHoverFromPoint(e.payload.x, e.payload.y);
      });

      const unUp = await listen("radial-menu-up", async () => {
        if (isRightDownRef.current) {
          if (visibleRef.current && selectedItemIdRef.current) {
            const itemId = selectedItemIdRef.current;
            const record = clipboardItems.find((r) => r.id === itemId);
            if (record) {
              try { await invoke("paste_text", { text: record.content }); }
              catch (e) { console.error("[RadialMenu] paste failed:", e); }
            }
          }
          resetState();
          getCurrentWindow().hide();
        }
      });

      return () => { unDown(); unMove(); unUp(); };
    };

    const cleanup = setup();
    const handleContextMenu = (e: Event) => e.preventDefault();
    document.addEventListener("contextmenu", handleContextMenu, true);

    const handleBlur = () => {
      if (isRightDownRef.current) {
        if (Date.now() - showTimestampRef.current < 1000) return;
        resetState();
        getCurrentWindow().hide();
      }
    };
    window.addEventListener("blur", handleBlur);

    return () => {
      cleanup.then((fn) => fn?.());
      document.removeEventListener("contextmenu", handleContextMenu, true);
      window.removeEventListener("blur", handleBlur);
    };
  }, [clipboardItems, resetState, updateHoverFromPoint, refreshData]);

  const filteredItems = searchQuery
    ? clipboardItems.filter((item) => item.content.toLowerCase().includes(searchQuery.toLowerCase()))
    : clipboardItems;

  return (
    <div className={`radial-menu-overlay${visible ? "" : " radial-menu-hidden"}`}>
      <div className="radial-menu-popup">
        <div className="radial-menu-nav">
          {(["clipboard", "snippets"] as TabKey[]).map((tab) => (
            <button key={tab}
              className={`radial-menu-nav-tab ${activeTab === tab ? "active" : ""}`}
              onClick={() => setActiveTab(tab)}>
              {tab === "clipboard" ? "📋 剪贴板" : "📝 短语"}
            </button>
          ))}
        </div>
        <div className="radial-menu-search">
          <input ref={searchRef} type="text" placeholder="搜索..." value={searchQuery}
            onChange={(e) => setSearchQuery(e.target.value)} className="radial-menu-search-input" />
        </div>
        <div className="radial-menu-list" data-radial-list>
          {filteredItems.length === 0 ? (
            <div className="radial-menu-empty">{searchQuery ? "无匹配结果" : "剪贴板为空"}</div>
          ) : (
            filteredItems.slice(0, MAX_ITEMS).map((item) => (
              <div key={item.id} className={`radial-menu-item ${selectedItemId === item.id ? "selected" : ""}`}
                data-radial-item-id={item.id}>
                {item.type === "image" ? (
                  <div className="radial-menu-item-text">[图片]</div>
                ) : (
                  <div className="radial-menu-item-text">
                    {item.content.length > 300 ? item.content.slice(0, 300) + "…" : item.content}
                  </div>
                )}
                <span className="radial-menu-item-time">{formatTime(item.timestamp)}</span>
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
