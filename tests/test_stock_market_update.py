"""Offline regression tests for the incremental market worker."""
import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SOURCE = Path(__file__).resolve().parents[1] / "stock-component"


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, SOURCE / filename)
    module = importlib.util.module_from_spec(spec)
    with patch.dict(sys.modules, {name: module}):
        spec.loader.exec_module(module)
    return module


screening = load("stock_screening", "screening.py")
with patch.dict(sys.modules, {"stock_screening": screening}):
    market = load("stock_market_scan", "market_scan.py")


class Daily:
    def __init__(self, failed=()):
        self.calls = []
        self.failed = failed

    def read(self, exchange, code, limit, through, adjust):
        self.calls.append((code, limit))
        if code in self.failed:
            raise OSError("offline")
        end = market.date.fromisoformat(through)
        return [dict(time=(end-market.timedelta(days=i)).isoformat(), open=10., close=10.,
                     high=10.2, low=9.8, volume=12.) for i in reversed(range(limit))]


class MarketUpdate(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        with patch.object(market, "LIBRARY", Path(tmp.name) / "test.db"):
            self.db = market.open_library()
        self.addCleanup(self.db.close)
        self.codes = [str(600000+i) for i in range(111)]
        self.roster = {"sh": {"date":"2026-12-17","source":"test","rows":[(code,code) for code in self.codes]}}

    def refresh(self, source, day="2026-12-17"):
        return market.update_library(self.db, source, self.roster, day, lambda *args, **kw: None)

    def test_resume_and_increment(self):
        self.assertEqual(self.refresh(Daily(self.codes[:3]))["failed"], 3)
        retry = Daily()
        self.assertEqual(self.refresh(retry)["downloaded"], 3)
        self.assertCountEqual([c for c, _ in retry.calls], self.codes[:3])
        self.assertEqual(self.refresh(Daily())["downloaded"], 0)
        latest = Daily()
        self.assertEqual(self.refresh(latest, "2026-12-18")["downloaded"], 111)
        self.assertCountEqual(latest.calls, [(c,24) for c in self.codes])
        self.assertEqual(self.db.execute("select count(*) from daily_archive").fetchone()[0],111)

    def test_archive_resumes_from_last_verified_overlap(self):
        self.refresh(Daily())
        with self.db:
            market.meta_set(self.db, market.SESSION_SLOT, "2026-12-17")
            self.db.execute("DELETE FROM bars WHERE code<>?", (self.codes[0],))
        pages = []
        def read(exchange, code, limit, through, *, start=""):
            pages.append((through, start))
            if len(pages) == 2:
                raise OSError("interrupted")
            size = limit if len(pages) == 1 else 5
            return Daily().read(exchange, code, size, through, "qfq")
        def archive():
            return market.archive_library(self.db, source, lambda *args, **kw: None)
        source = Daily()
        source.read = read
        self.assertEqual(archive(), {"added":595,"failed":1,"completed":0})
        self.assertEqual(archive(), {"added":0,"failed":0,"completed":1})
        self.assertTrue(pages[0][1])
        self.assertLess(pages[1][0], pages[0][0])
        self.assertEqual(pages[1], pages[2])
        self.assertEqual(pages[3], (pages[2][0], ""))
        archive()
        self.assertEqual(len(pages), 4)
        blob, = self.db.execute("SELECT payload FROM daily_archive").fetchone()
        self.assertEqual(len(market.unpack(blob)), 855)

    def test_stop_after_72_failures(self):
        source = Daily(self.codes)
        self.assertEqual(self.refresh(source)["failed"],72)
        self.assertEqual(len(source.calls),72)

    def test_recovery_near_checkpoint(self):
        source = Daily(self.codes[:71])
        self.assertEqual(self.refresh(source)["downloaded"],40)
        self.assertCountEqual([c for c, _ in source.calls], self.codes)

    def test_changed_adjustment_reloads_full_window(self):
        src = Daily()
        bars = src.read("sh","600000",260,"2026-12-17","qfq")
        bars[-3]["close"] -= .01
        market.refresh_bars(src,"sh","600000","2026-12-18",bars)
        self.assertEqual([n for _, n in src.calls],[260,24,260])
        self.assertEqual(screening.technical(bars)["atr"],screening.technical(bars,atr_only=True)["atr"])

    def test_price_plans_shared(self):
        self.refresh(Daily())
        with self.db:
            market.meta_set(self.db, market.SESSION_SLOT, "2026-12-17")
            with patch.object(market,"odds_input",wraps=market.odds_input) as plan:
                first = market.read_result(self.db,self.roster,0,"market","v1")
                market.read_odds_reference(self.db,self.roster,"2026-12-17","v1")
                self.assertEqual(plan.call_count,111)
            self.assertEqual(first["rows"],market.read_result(self.db,self.roster,0)["rows"])


if __name__ == "__main__":
    unittest.main()
