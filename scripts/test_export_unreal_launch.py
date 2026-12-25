"""Exercise real lookup choices without requiring Unreal in CI."""

import unittest
from unittest.mock import Mock

from export_unreal_launch import snapshot


class LaunchTests(unittest.TestCase):
    def test_separate_class_world_and_effective_map_lookups(self):
        ue = Mock()
        ue.World = Mock
        api = ue.SystemLibrary
        base = ue.load_class.return_value
        base.get_path_name.return_value = "/Script/Game.Mode"
        settings = ue.GameMapsSettings.get_game_maps_settings.return_value
        settings.get_editor_property.return_value.export_text.return_value = "/Game/Start.Start"
        entry = Mock()
        entry.get_path_name.return_value = "/Game/Menu.Menu"
        entry.get_editor_property.side_effect = {
            "map_id": "Map:/Feature/Arena",
            "experience_id": "Mode:Fight",
        }.__getitem__
        ue.load_asset.side_effect = {
            "/Game/Start.Start": None,
            "/Game/Menu.Menu": entry,
        }.__getitem__
        api.conv_primary_asset_id_to_string.side_effect = str
        api.get_primary_asset_id_list.return_value = ["Map:Z", "Map:A"]
        api.get_soft_object_reference_from_primary_asset_id.return_value = None
        cls = api.get_soft_class_reference_from_primary_asset_id.return_value
        cls.get_path_name.return_value = "/Feature/Fight.Fight_C"
        ue.MathLibrary.class_is_child_of.return_value = False
        plan = {
            "base": "/Script/Game.Mode",
            "menus": ["/Game/Menu.Menu"],
            "experience_type": "Mode",
        }
        result = snapshot(ue, plan, "commit")
        self.assertEqual(result["maps"], ["Map:A", "Map:Z"])
        self.assertEqual(result["default_map"]["requested"], "/Game/Start.Start")
        self.assertIsNone(result["menus"][0]["map"]["resolved"])
        self.assertFalse(result["menus"][0]["experience"]["subclass"])
        ue.MathLibrary.class_is_child_of.assert_called_once_with(cls, base)
        api.get_soft_object_reference_from_primary_asset_id.assert_called_once_with(
            "Map:/Feature/Arena"
        )
        api.get_soft_class_reference_from_primary_asset_id.assert_called_once_with("Mode:Fight")
        entry.get_path_name.return_value = "/Other/Menu.Menu"
        with self.assertRaisesRegex(ValueError, "canonical menu"):
            snapshot(ue, plan, "commit")
