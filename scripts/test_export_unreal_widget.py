"""Test the editor boundary without importing Unreal in CI."""

import unittest
from unittest.mock import Mock

from export_unreal_widget import snapshot


class WidgetTests(unittest.TestCase):
    def setUp(self):
        widget = Mock()
        path = "/Game/Menu.Menu"
        widget.get_path_name.return_value = path
        graph = Mock()
        graph.get_path_name.return_value = path + ":EventGraph"
        self.event = Mock()
        self.event.get_class.return_value.get_name.return_value = "K2Node_Event"
        self.event.get_outer.return_value = graph
        self.event.get_name.return_value = "TickEvent"
        self.call = Mock()
        self.call.get_class.return_value.get_name.return_value = "K2Node_CallFunction"
        self.call.get_outer.return_value = graph
        self.call.get_name.return_value = "Write"
        self.call.find_then_pin.return_value.is_valid.return_value = False
        self.value = Mock()
        self.value.get_pin_name.return_value = "InText"
        self.value.get_pin_value.return_value = "private literal"
        self.value.list_connected_pins.return_value = []
        self.call.list_input_pins.return_value = [self.value]
        self.start = self.event.find_then_pin.return_value
        self.start.get_pin_name.return_value = "then"
        self.end = self.call.find_execute_pin.return_value
        self.end.get_pin_name.return_value = "execute"
        self.start.list_connected_pins.return_value = [self.end]
        self.end.list_connected_pins.return_value = [self.start]
        self.end.get_owning_node.return_value = self.call
        self.engine = Mock(WidgetBlueprint=Mock)
        self.engine.load_asset.return_value = widget
        self.engine.ObjectIterator.return_value = [self.event, self.call]
        library = self.engine.BlueprintEditorLibrary
        library.list_graphs.return_value = [graph]
        self.refs = {self.event: "entry self.Tick", self.call: "TextBlock.SetText"}
        library.get_node_reference.side_effect = self.refs.__getitem__
        self.plan = {"revision": "test", "widgets": [path]}

    def test_default_requires_unlinked_data(self):
        graph = snapshot(self.engine, self.plan)["graphs"][0]
        self.assertEqual(graph["then"], "Write")
        self.assertEqual(graph["calls"][0]["defaults"], ["InText"])
        self.assertNotIn("private literal", str(graph))
        self.value.list_connected_pins.return_value = [Mock()]
        self.assertEqual(snapshot(self.engine, self.plan)["graphs"][0]["calls"][0]["defaults"], [])

    def test_boundary_stops(self):
        for kind in ("K2Node_IfThenElse", "K2Node_MacroInstance", "K2Node_CallParentFunction"):
            self.call.get_class.return_value.get_name.return_value = kind
            self.assertEqual(snapshot(self.engine, self.plan)["graphs"][0]["calls"], [])
        self.call.get_class.return_value.get_name.return_value = "K2Node_CallFunction"
        self.start.is_same_native_pin.return_value = False
        self.assertEqual(snapshot(self.engine, self.plan)["graphs"][0]["calls"], [])
        self.start.is_same_native_pin.return_value = True
        self.end.list_connected_pins.return_value = [self.start, Mock()]
        self.assertEqual(snapshot(self.engine, self.plan)["graphs"][0]["calls"], [])

    def test_actor_receive_tick_not_startup_or_widget_tick(self):
        plan = {"revision": "test", "actors": self.plan["widgets"]}
        self.engine.Blueprint = Mock
        self.engine.Actor = Mock
        self.refs[self.call] = "GameplayStatics.GetAllActorsOfClass"
        for ref in ("entry self.ReceiveBeginPlay", "entry self.Tick"):
            self.refs[self.event] = ref
            self.assertEqual(snapshot(self.engine, plan)["graphs"], [])
        self.refs[self.event] = "entry self.ReceiveTick"
        result = snapshot(self.engine, plan)
        self.assertEqual(result["actors"], plan["actors"])
        self.assertNotIn("widgets", result)
        self.assertEqual(result["graphs"][0]["calls"][0]["reference"], self.refs[self.call])
        self.engine.get_default_object.return_value = object()
        with self.assertRaises(ValueError):
            snapshot(self.engine, plan)
        with self.assertRaises(ValueError):
            snapshot(self.engine, plan | self.plan)

    def test_component_identity_and_primary_tick_default(self):
        plan = {"revision": "test", "components": self.plan["widgets"]}
        self.engine.Blueprint = Mock
        self.engine.ActorComponent = Mock
        default = self.engine.get_default_object.return_value
        tick = Mock()
        default.get_editor_property.side_effect = {"primary_component_tick": tick}.__getitem__
        for ref in ("entry self.ReceiveBeginPlay", "entry self.ReceiveAsyncPhysicsTick"):
            self.refs[self.event] = ref
            self.assertEqual(snapshot(self.engine, plan)["graphs"], [])
        self.refs[self.event] = "entry self.ReceiveTick"
        for enabled in (False, True):
            tick.get_editor_property.side_effect = {"start_with_tick_enabled": enabled}.__getitem__
            result = snapshot(self.engine, plan)
            self.assertEqual(result["components"], plan["components"])
            self.assertIs(result["graphs"][0]["start_with_tick_enabled"], enabled)
        self.engine.get_default_object.return_value = object()
        with self.assertRaisesRegex(ValueError, "ActorComponent"):
            snapshot(self.engine, plan)

    def test_not_ticks(self):
        for ref in ("entry self.Construct", "entry self.OnClicked"):
            self.refs[self.event] = ref
            self.assertEqual(snapshot(self.engine, self.plan)["graphs"], [])
        self.refs[self.event] = "entry self.Tick"
        self.engine.BlueprintEditorLibrary.list_graphs.return_value = []
        self.assertEqual(snapshot(self.engine, self.plan)["graphs"], [])
