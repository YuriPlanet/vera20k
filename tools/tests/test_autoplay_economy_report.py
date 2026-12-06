"""Synthetic receipt protocol tests, not execution of the native match binary."""
import copy
import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from tools import autoplay_economy_report as report

def holder(product=None,progress=0,balance=0,queued=0,on_hold=False,
           suspended=False,running=False,complete=False):
    return dict(product=product,progress=progress,balance=balance,queued=queued,
                on_hold=on_hold,suspended=suspended,running=running,complete=complete)

def product(entity=12,type_name="TEST"):
    return dict(type=type_name,entity=entity)

def sample(tick=0,cash=14000,spent=100,power=0):
    return dict(tick=tick,credits=cash,spent=spent,
                earned=report.signed32(cash+spent),
                power_output=100,power_drain=100-power,power_balance=power,
                lines=[dict(category=category,focus_candidates=1,holder=None)
                       for category in report.CATEGORIES])

def receipt(rows=None,progress=150,ticks=300,outcome="timeout",terminal=None):
    if rows is None:
        rows=[sample(0),sample(150),sample(300)]
    if terminal is None:
        terminal=ticks
    head=dict(schema=1,house="Player",progress=progress,requested_ticks=ticks)
    return "\n".join([report.HEADER+json.dumps(head)]
                    +[report.SAMPLE+json.dumps(row) for row in rows]
                    +[f"autoplay-match: {outcome} at tick {terminal}"])+"\n"

class EconomyReceiptTests(unittest.TestCase):
    def test_basic_receipt_and_absent_holder_not_no_factory(self):
        result=report.summarize(receipt())
        self.assertEqual(result["sample_count"],3)
        self.assertEqual(result["scope"],"sample_counts_not_frame_durations")
        line=result["lines"]["Building"]
        self.assertEqual(line["state_samples"]["absent"],3)
        self.assertEqual(line["focus_present_samples"],3)
        self.assertEqual(line["rich_empty_or_absent_samples"],3)
        self.assertEqual(line["holder_present_samples"],0)

    def test_all_states_and_raw_flags(self):
        states=[
            (None,"absent"),(holder(),"empty"),
            (holder(queued=2),"queued_without_product"),
            (holder(product(),progress=54,suspended=True,complete=True),"complete_pending"),
            (holder(product(),suspended=True,on_hold=True),"suspended"),
            (holder(product(),on_hold=True,running=True),"funds_hold"),
            (holder(product(),running=True),"running"),
            (holder(product()),"stopped")]
        rows=[]
        for index,(h,expected) in enumerate(states):
            row=sample(index*150)
            row["lines"][3]["holder"]=h
            self.assertEqual(report.classify(row["lines"][3]),expected)
            rows.append(row)
        line=report.summarize(receipt(rows,ticks=1050))["lines"]["Vehicle"]
        self.assertEqual(line["state_samples"],dict.fromkeys(report.STATES,1))
        self.assertEqual(line["raw_flag_samples"]["on_hold"],2)
        self.assertEqual(line["raw_flag_samples"]["running"],2)
        self.assertEqual(line["raw_flag_samples"]["suspended"],2)

    def test_short_endpoint_and_early_defeat(self):
        self.assertEqual(report.summarize(receipt([sample(0),sample(150),sample(190)],
            ticks=190))["terminal"]["tick"],190)
        self.assertEqual(report.summarize(receipt([sample(0),sample(150),sample(161)],
            ticks=900,outcome="lost",terminal=161))["sample_count"],3)
        self.assertEqual(report.summarize(receipt([sample(0)],ticks=0))["sample_count"],1)

    def test_missing_duplicate_reordered_samples_and_bad_terminal(self):
        for rows in ([sample(0),sample(300)], [sample(0),sample(150),sample(150)],
                     [sample(150),sample(0),sample(300)], [sample(0),sample(150),sample(299)]):
            with self.assertRaises(ValueError):
                report.summarize(receipt(rows))
        for text in (receipt(terminal=150),receipt()+receipt(),
                     receipt().rsplit("autoplay-match: timeout",1)[0],
                     receipt(progress=0)):
            with self.assertRaises(ValueError):
                report.summarize(text)

    def test_invalid_json_and_native_invariants(self):
        for mutate in (
            lambda r:r.update(earned=0),
            lambda r:r["lines"].pop(),
            lambda r:r["lines"][1].update(focus_candidates=2),
            lambda r:r["lines"][3].update(holder=holder(product(),progress=55)),
            lambda r:r["lines"][3].update(holder=holder(product(),progress=54)),
            lambda r:r["lines"][3].update(holder=holder(product(),suspended=True,running=True)),
            lambda r:r.update(spent=True),
            lambda r:r["lines"][3].update(holder=holder(product(),queued=-1)),
        ):
            row=sample(0)
            mutate(row)
            with self.assertRaises(ValueError):
                report.summarize(receipt([row,sample(150),sample(300)]))
        with self.assertRaises(ValueError):
            report.summarize(receipt().replace('"schema": 1','"schema": 1, "schema": 1'))

    def test_same_product_requires_stable_identity_and_unfinished_state(self):
        rows=[sample(tick) for tick in (0,150,300,450,600,750)]
        for row,entity,progress in zip(rows,(7,7,7,8,None,None),(1,1,2,2,2,2)):
            row["lines"][3]["holder"]=holder(product(entity),progress=progress,running=True)
        line=report.summarize(receipt(rows,ticks=750))["lines"]["Vehicle"]
        self.assertEqual(line["adjacent_same_unfinished_product_pairs"],2)
        self.assertEqual(line["adjacent_same_unfinished_progress_unchanged"],1)

    def test_stale_empty_balance_not_active_commitment(self):
        rows=[sample(0),sample(150),sample(300)]
        rows[0]["lines"][3]["holder"]=holder(balance=10000,progress=54)
        rows[1]["lines"][3]["holder"]=holder(product(),balance=500,queued=2)
        rows[2]["lines"][3]["holder"]=holder(product(),balance=600,queued=1)
        line=report.summarize(receipt(rows))["lines"]["Vehicle"]
        self.assertEqual(line["max_active_unpaid_balance"],600)
        self.assertEqual(line["max_queued"],2)
        self.assertEqual(line["empty_holder_positive_balance_samples"],1)
        self.assertEqual(line["max_empty_holder_positive_balance"],10000)
        first=report.summarize(receipt(rows))["holder_balance_samples"][0]
        self.assertEqual(first["legacy_held_balance_saturating"],10000)
        self.assertEqual(first["corrected_held_balance_saturating"],0)

    def test_native_wrap_counters_and_negative_delta(self):
        rows=[sample(0,10,report.I32_MAX-2),sample(150,11,report.I32_MIN+2),
              sample(300,9,report.I32_MIN+1)]
        result=report.summarize(receipt(rows))
        self.assertEqual(result["intervals"][0]["spent_counter_signed_modular_change"],5)
        self.assertEqual(result["intervals"][0]["earned_counter_signed_modular_change"],6)
        self.assertTrue(result["intervals"][1]["spent_counter_negative_change"])

    def test_threshold_and_power_diagnostics(self):
        rows=[sample(0,12000,power=-1),sample(150,11999),sample(300,12000)]
        rows[2]["lines"][3]["focus_candidates"]=0
        result=report.summarize(receipt(rows))
        self.assertEqual(result["sampled_negative_power"],1)
        self.assertEqual(result["wallet"]["min"],11999)
        self.assertEqual(result["lines"]["Vehicle"]["rich_empty_or_absent_samples"],1)
        self.assertEqual(report.summarize(receipt(rows),13000)["lines"]["Vehicle"]
                         ["rich_empty_or_absent_samples"],0)

    def test_actual_budget_phase_receipt_and_legacy_compatibility(self):
        self.assertEqual(report.summarize(receipt())["decision_budget_ledger"],[])
        ledger=dict(tick=600,cash=10000,committed=2000,initial_free=5000,
                    effective_free=7000,pre_lines_proposed=1000,line_input_free=6000,
                    line_input_committed=3000,remaining_free=3500,remaining_committed=4000,
                    after_lines_proposed=2000,yard_reserve=500,quality_reserve=1000)
        line="[INFO] "+report.LEDGER_MARKER+" ".join(f"{k}={v}" for k,v in ledger.items())
        result=report.summarize(receipt()+line+"\n")["decision_budget_ledger"][0]
        self.assertEqual(result["unreserved_free"],8000)
        self.assertEqual(result["initial_reserve_effective"],3000)
        self.assertEqual(result["released_reserve_effective"],2000)
        self.assertEqual(result["remaining_free"],3500)

    def test_budget_phase_receipt_rejects_invalid_or_duplicate(self):
        ledger=dict(tick=600,cash=10000,committed=2000,initial_free=5000,
                    effective_free=7000,pre_lines_proposed=1000,line_input_free=6000,
                    line_input_committed=3000,remaining_free=3500,remaining_committed=4000,
                    after_lines_proposed=2000,yard_reserve=500,quality_reserve=1000)
        def line(values):
            return report.LEDGER_MARKER+" ".join(f"{k}={v}" for k,v in values.items())+"\n"
        for changes in (dict(line_input_free=6001),dict(effective_free=9000),
                        dict(remaining_free=7000),dict(remaining_committed=2999),
                        dict(pre_lines_proposed=-1)):
            with self.assertRaises(ValueError):
                report.budget_ledger(line(dict(ledger,**changes)))
        with self.assertRaises(ValueError):
            report.budget_ledger(line(ledger)*2)
        with self.assertRaises(ValueError):
            report.budget_ledger(report.LEDGER_MARKER+"tick=600\n")

    def test_held_balance_accounting_saturates_without_changing_raw_fields(self):
        rows=[sample(0),sample(150),sample(300)]
        rows[0]["lines"][0]["holder"]=holder(product(),balance=report.I32_MAX)
        rows[0]["lines"][1]["holder"]=holder(balance=report.I32_MAX)
        rows[0]["lines"][3]["holder"]=holder(balance=-10)
        result=report.summarize(receipt(rows))
        first=result["holder_balance_samples"][0]
        self.assertEqual(first["active_balance"],report.I32_MAX)
        self.assertEqual(first["empty_holder_balance"],report.I32_MAX)
        self.assertEqual(first["legacy_held_balance_saturating"],report.I32_MAX)
        self.assertEqual(first["corrected_held_balance_saturating"],report.I32_MAX)
        self.assertEqual(result["samples"][0]["lines"][3]["holder"]["balance"],-10)

    def test_production_trace_legacy_receipt_has_no_observed_events(self):
        trace=report.summarize(receipt())["production_trace"]
        self.assertFalse(trace["observed"])
        self.assertEqual(trace["local_events"],0)
        self.assertEqual(trace["counts"]["begin"]["board"]["queued"],0)

    def test_production_trace_boundary_counts_and_owner_filter(self):
        def board(stage,action="begin",house="Player",tick=1):
            return dict(schema=1,source="board",house=house,tick=tick,
                action=action,stage=stage,requested_type_id=22,category=None)
        def native(stage,action="begin",force=False,house="Player",refusal=None):
            return dict(schema=1,source="native",house=house,tick=2,
                action=action,stage=stage,requested_type="TEST",category="Vehicle",
                force=force,refusal=refusal,before=None,after=None)
        events=[board("proposed"),board("queued"),board("scope_yield"),
                board("queue_capacity_wait"),board("board_budget_wait"),
                native("returned_ok"),native("returned_ok",force=True),
                native("returned_err",action="place",refusal="NotReady"),
                board("queued",house="Enemy"),board("queued",house=None)]
        text=receipt()+"".join("[INFO] "+report.TRACE_MARKER+json.dumps(e)+"\n" for e in events)
        tr=report.summarize(text)["production_trace"]
        self.assertTrue(tr["observed"])
        self.assertEqual(tr["local_events"],8)
        self.assertEqual(tr["other_house_events"],1)
        self.assertEqual(tr["unknown_house_events"],1)
        self.assertEqual(tr["counts"]["begin"]["board"]["queued"],1)
        self.assertEqual(tr["counts"]["begin"]["board"]["scope_yield"],1)
        self.assertEqual(tr["counts"]["begin"]["receiver"]["forced"]["returned_ok"],1)
        self.assertEqual(tr["counts"]["place"]["native_refusals"],{"NotReady":1})
        self.assertEqual(tr["events"],events[:8])

    def test_production_trace_native_holder_snapshots_remain_distinct(self):
        before=dict(product=dict(type_id=22,type="TEST",entity=91),progress=54,
                    queued=1,balance=0,suspended=True,on_hold=False,complete=True)
        after=dict(product=dict(type_id=22,type="TEST",entity=92),progress=0,
                   queued=0,balance=800,suspended=False,on_hold=False,complete=False)
        row=dict(schema=1,source="native",house="Player",tick=19,action="place",
                 stage="returned_ok",requested_type=None,category="Vehicle",
                 force=False,refusal=None,before=before,after=after)
        trace=report.production_trace(report.TRACE_MARKER+json.dumps(row),"Player")
        self.assertEqual(trace["events"][0]["before"]["product"]["entity"],91)
        self.assertEqual(trace["events"][0]["after"]["product"]["entity"],92)

    def test_production_trace_rejects_inconsistent_return_and_holder(self):
        row=dict(schema=1,source="native",house="Player",tick=1,action="place",
                 stage="returned_ok",requested_type=None,category="Ship",
                 force=False,refusal=None,before=None,after=None)
        invalid=[
            dict(row,refusal="Other"),dict(row,stage="returned_err"),
            dict(row,force=True),dict(row,tick=True),dict(row,category="Invalid"),
            dict(row,before=dict(product=None,progress=54,queued=0,balance=0,
                                suspended=True,on_hold=False,complete=True)),
            dict(row,after=dict(product=None,progress=0,queued=0,balance=0,
                               suspended=True,on_hold=False,complete=False),category=None)
        ]
        for bad in invalid:
            with self.subTest(row=bad):
                with self.assertRaises(ValueError):
                    report.production_trace(report.TRACE_MARKER+json.dumps(bad),"Player")

    def test_production_trace_rejects_invalid_board_selector(self):
        row=dict(schema=1,source="board",house="Player",tick=1,action="begin",
                 stage="queued",requested_type_id=22,category=None)
        for changes in (dict(category="Vehicle"),dict(requested_type_id=None),
                        dict(requested_type_id=None,category="Vehicle"),
                        dict(stage="returned_ok"),dict(requested_type_id=-1)):
            with self.assertRaises(ValueError):
                report.production_trace(report.TRACE_MARKER+json.dumps(dict(row,**changes)),"Player")

    def test_production_trace_allows_multiple_events_at_same_tick(self):
        row=dict(schema=1,source="board",house="Player",tick=1,action="place",
                 stage="queued",requested_type_id=None,category="Infantry")
        line=report.TRACE_MARKER+json.dumps(row)+"\n"
        tr=report.production_trace(line+line,"Player")
        self.assertEqual(tr["counts"]["place"]["board"]["queued"],2)
        self.assertEqual(tr["local_events"],2)

    def test_production_trace_rejects_truncated_or_duplicate_json_keys(self):
        for payload in ("{", "[]", '{"schema":1,"schema":1}'):
            with self.assertRaises(ValueError):
                report.production_trace(report.TRACE_MARKER+payload,"Player")

    def test_cli_writes_new_report_without_overwriting(self):
        with TemporaryDirectory() as tmp:
            root=Path(tmp)
            log=root/"fixture.log"
            log.write_text(receipt(),encoding="utf-8")
            output=root/"report.json"
            self.assertEqual(report.main([str(log),"--out",str(output)]),0)
            before=output.read_bytes()
            with self.assertRaises(SystemExit):
                report.main([str(log),"--out",str(output)])
            self.assertEqual(output.read_bytes(),before)
            self.assertEqual(json.loads(before)["sample_count"],3)

if __name__=="__main__":
    unittest.main()
