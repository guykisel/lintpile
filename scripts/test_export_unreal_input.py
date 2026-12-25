"""Exercise the optional editor adapter without requiring an engine installation."""

import unittest
from unittest.mock import Mock

from export_unreal_input import snapshot


class ExportTests(unittest.TestCase):
    def test_export_preserves_mapping_identity_and_rejects_invalid_keys(self):
        action = Mock()
        action.get_path_name.return_value = "/Game/Jump.Jump"
        action.get_editor_property.return_value = "Boolean"
        key = Mock()
        key.export_text.return_value = "SpaceBar"
        trigger = Mock()
        trigger.get_class.return_value.get_path_name.return_value = "/Script/Test.Pressed"
        row = Mock()
        row.get_editor_property.side_effect = {
            "action": action,
            "key": key,
            "modifiers": [],
            "triggers": [trigger],
        }.__getitem__
        defaults = Mock()
        defaults.get_editor_property.side_effect = {"mappings": [row]}.__getitem__
        context = Mock()
        context.get_path_name.return_value = "/Game/Base.Base"
        context.get_editor_property.side_effect = {"default_key_mappings": defaults}.__getitem__
        engine = Mock(InputAction=Mock, InputMappingContext=Mock)
        engine.SystemLibrary.get_engine_version.return_value = "5.9"
        engine.InputLibrary.key_is_gamepad_key.return_value = False
        engine.InputLibrary.key_is_keyboard_key.return_value = True
        engine.InputLibrary.key_is_valid.return_value = True
        engine.load_asset.side_effect = {
            "/Game/Jump.Jump": action,
            "/Game/Base.Base": context,
        }.__getitem__
        plan = {"active": ["/Game/Base.Base"], "required": ["/Game/Jump.Jump"]}
        result = snapshot(engine, plan)
        self.assertEqual(result["version"], 1)
        self.assertEqual(
            result["contexts"][0]["mappings"],
            [
                {
                    "action": "/Game/Jump.Jump",
                    "key": "SpaceBar",
                    "value_type": "Boolean",
                    "device": "keyboard",
                    "modifiers": [],
                    "triggers": ["/Script/Test.Pressed"],
                }
            ],
        )
        engine.InputLibrary.key_is_valid.return_value = False
        with self.assertRaises(ValueError):
            snapshot(engine, plan)
