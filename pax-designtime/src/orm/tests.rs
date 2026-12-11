#[cfg(test)]
mod tests {
    use crate::orm::{runtime_abi_identity, PaxManifestORM, ReloadType};
    use pax_manifest::{
        pax_runtime_api::{PaxValue, Size},
        ComponentDefinition, ComponentTemplate, LiteralBlockDefinition, PaxManifest,
        SettingsBlockElement, TemplateNodeDefinition, TimelineBlockElement, TimelineDefinition,
        TimelineKeyframe, TimelineMarker, TimelineSelectorBlockDefinition, TimelineSelectorElement,
        TimelineTrackDefinition, TimelineTrackElement, Token, TypeDefinition, TypeId,
        ValueDefinition,
    };
    use std::collections::{BTreeMap, HashMap};

    fn create_basic_manifest() -> PaxManifest {
        let mut components = BTreeMap::new();
        let type_id: TypeId = TypeId::build_singleton("Component1", Some("Component1"));
        components.insert(
            type_id.clone(),
            ComponentDefinition {
                has_root_initializer: false,
                defaults: Vec::new(),
                default_source: None,
                document: None,
                type_id: type_id.clone(),
                is_main_component: false,
                is_primitive: false,
                is_struct_only_component: false,
                module_path: "module_path1".to_string(),
                primitive_instance_import_path: None,
                template: None,
                settings: Some(vec![SettingsBlockElement::SelectorBlock(
                    Token::new_without_location("existing_selector".to_string()),
                    LiteralBlockDefinition::new(vec![]),
                )]),
                timelines: vec![],
                camera: None,
                route_branch: None,
            },
        );

        PaxManifest {
            components,
            main_component_type_id: type_id,
            type_table: HashMap::new(),
            assets_dirs: vec![],
            engine_import_path: "".to_string(),
        }
    }

    #[test]
    fn spatial_reload_checks_target_capability_before_mutating_the_manifest() {
        let manifest = create_basic_manifest();
        let mut orm = PaxManifestORM::new(manifest.clone());
        let mut incoming = manifest.clone();
        let component = incoming
            .components
            .get_mut(&manifest.main_component_type_id)
            .unwrap();
        component.settings = Some(vec![SettingsBlockElement::SelectorBlock(
            Token::new_without_location("self".into()),
            LiteralBlockDefinition::new(vec![pax_manifest::SettingElement::Setting(
                Token::new_without_location("rotate_y".into()),
                ValueDefinition::LiteralValue(PaxValue::Rotation(
                    pax_manifest::pax_runtime_api::Rotation::Degrees(30.into()),
                )),
            )]),
        )]);
        let result = orm.set_initial_server_manifest(incoming.clone());
        if pax_manifest::pax_runtime_api::SUPPORTS_3D {
            assert!(result.is_ok());
            assert!(orm.get_manifest().requires_3d());
        } else {
            assert!(result.unwrap_err().to_string().contains("3d"));
            assert!(!orm.get_manifest().requires_3d());
            assert!(orm.take_reload_queue().is_empty());
        }
        let result = orm.replace_template(
            manifest.main_component_type_id.clone(),
            ComponentTemplate::new(manifest.main_component_type_id.clone(), None),
            incoming.components[&manifest.main_component_type_id]
                .settings
                .clone()
                .unwrap(),
            vec![],
            None,
        );
        assert_eq!(result.is_ok(), pax_manifest::pax_runtime_api::SUPPORTS_3D);
        if !pax_manifest::pax_runtime_api::SUPPORTS_3D {
            assert!(!orm.get_manifest().requires_3d());
        }
    }

    fn handler(event: &str, target: &str) -> SettingsBlockElement {
        SettingsBlockElement::Handler(
            Token::new_without_location(event.to_string()),
            vec![Token::new_without_location(target.to_string())],
        )
    }

    fn self_opacity_timeline(value: i64) -> TimelineDefinition {
        TimelineDefinition {
            name: Some(Token::new_without_location("entrance".to_string())),
            elements: vec![TimelineBlockElement::SelectorBlock(
                Token::new_without_location("self".to_string()),
                TimelineSelectorBlockDefinition {
                    elements: vec![TimelineSelectorElement::Track(
                        Token::new_without_location("opacity".to_string()),
                        TimelineTrackDefinition {
                            elements: vec![TimelineTrackElement::Keyframe(TimelineKeyframe {
                                marker: TimelineMarker::Frame(0),
                                value: ValueDefinition::LiteralValue(PaxValue::Numeric(
                                    value.into(),
                                )),
                                easing: None,
                            })],
                            ..Default::default()
                        },
                    )],
                },
            )],
            ..Default::default()
        }
    }

    #[test]
    fn camera_only_update_respects_the_runtime_capability() {
        let mut manifest = create_basic_manifest();
        let id = manifest.main_component_type_id.clone();
        let template = ComponentTemplate::new(id.clone(), None);
        manifest.components.get_mut(&id).unwrap().template = Some(template.clone());
        let settings = manifest.components[&id].settings.clone().unwrap();
        let camera = LiteralBlockDefinition::new(vec![pax_manifest::SettingElement::Setting(
            Token::new_without_location("zoom".into()),
            ValueDefinition::LiteralValue(PaxValue::Numeric(2.into())),
        )]);
        let mut orm = PaxManifestORM::new(manifest);
        let update = orm.replace_template(
            id.clone(),
            template.clone(),
            settings.clone(),
            vec![],
            Some(camera),
        );
        if !pax_manifest::pax_runtime_api::SUPPORTS_3D {
            assert_eq!(update.unwrap_err(), pax_manifest::capabilities::REQUIRES_3D);
            assert!(orm.take_reload_queue().is_empty());
            assert!(orm.get_manifest().components[&id].camera.is_none());
            return;
        }
        update.unwrap();
        assert_eq!(orm.take_reload_queue(), [ReloadType::Camera].into());
        assert!(orm.get_manifest().components[&id].camera.is_some());
        orm.replace_template(id.clone(), template, settings, vec![], None)
            .unwrap();
        assert_eq!(orm.take_reload_queue(), [ReloadType::Camera].into());
        assert!(orm.get_manifest().components[&id].camera.is_none());
    }

    #[test]
    fn template_update_replaces_timelines_and_rebuilds_component_property_layers() {
        let mut manifest = create_basic_manifest();
        let main_type_id = manifest.main_component_type_id.clone();
        manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .timelines = vec![self_opacity_timeline(0)];
        let template = ComponentTemplate::new(main_type_id.clone(), None);
        let mut orm = PaxManifestORM::new(manifest);

        orm.replace_template(
            main_type_id.clone(),
            template,
            vec![],
            vec![self_opacity_timeline(1)],
            None,
        )
        .unwrap();

        assert_eq!(
            orm.get_manifest().components[&main_type_id].timelines.len(),
            1
        );
        let mut component_properties = BTreeMap::new();
        orm.get_manifest()
            .merge_component_self_timelines_with_properties(
                &main_type_id,
                &mut component_properties,
            );
        let Some(ValueDefinition::Timeline(opacity_track)) = component_properties.get("opacity")
        else {
            panic!("component opacity should be rebuilt as a timeline property");
        };
        let Some(TimelineTrackElement::Keyframe(keyframe)) = opacity_track.elements.first() else {
            panic!("component opacity timeline should contain its edited keyframe");
        };
        assert!(matches!(
            &keyframe.value,
            ValueDefinition::LiteralValue(PaxValue::Numeric(value)) if value.to_int() == 1
        ));
        assert_eq!(orm.take_reload_queue(), [ReloadType::Tree].into());

        orm.undo().unwrap();
        let mut restored_properties = BTreeMap::new();
        orm.get_manifest()
            .merge_component_self_timelines_with_properties(
                &main_type_id,
                &mut restored_properties,
            );
        let Some(ValueDefinition::Timeline(restored_track)) = restored_properties.get("opacity")
        else {
            panic!("undo should restore the previous timeline property");
        };
        let Some(TimelineTrackElement::Keyframe(restored_keyframe)) =
            restored_track.elements.first()
        else {
            panic!("restored opacity timeline should contain its previous keyframe");
        };
        assert!(matches!(
            &restored_keyframe.value,
            ValueDefinition::LiteralValue(PaxValue::Numeric(value)) if value.to_int() == 0
        ));
        assert_eq!(orm.take_reload_queue(), [ReloadType::Tree].into());
    }

    #[test]
    fn test_add_and_undo_node() {
        let mut orm = PaxManifestORM::new(create_basic_manifest());
        let type_id: TypeId = TypeId::build_singleton("Component1", Some("Component1"));
        let rectangle_type_id: TypeId = TypeId::build_singleton("Rectangle", Some("Rectangle"));

        // Build and configure a new node
        let mut node_builder = orm.build_new_node(type_id.clone(), rectangle_type_id);

        node_builder
            .set_property_from_typed("x", Some(Size::Pixels(10.into())))
            .unwrap();
        node_builder.save().unwrap();

        assert!(orm
            .get_manifest()
            .components
            .get(&type_id)
            .unwrap()
            .template
            .is_some());

        // Undo the creation
        orm.undo().unwrap();

        assert!(orm
            .get_manifest()
            .components
            .get(&type_id)
            .unwrap()
            .template
            .is_some());
    }

    #[test]
    fn mounted_revision_only_confirms_a_pristine_valid_manifest() {
        let mut orm = PaxManifestORM::new(create_basic_manifest());
        assert!(orm.confirm_mounted_template());
        assert_eq!(orm.get_manifest_version().get(), 0);
        assert!(orm.take_reload_queue().is_empty());

        let mut edited = PaxManifestORM::new(create_basic_manifest());
        edited.increment_manifest_version();
        assert!(!edited.confirm_mounted_template());
        assert!(!edited.manifest_loaded_from_server.get());

        let mut invalid = create_basic_manifest();
        invalid.components.remove(&invalid.main_component_type_id);
        assert!(!PaxManifestORM::new(invalid).confirm_mounted_template());
    }

    #[test]
    fn initial_server_manifest_matching_pristine_manifest_does_not_reload() {
        let manifest = create_basic_manifest();
        let mut orm = PaxManifestORM::new(manifest.clone());

        orm.set_initial_server_manifest(manifest).unwrap();

        assert!(orm.manifest_loaded_from_server.get());
        assert_eq!(orm.get_manifest_version().get(), 0);
        assert!(orm.take_reload_queue().is_empty());
    }

    fn manifest_with_template() -> PaxManifest {
        let mut manifest = create_basic_manifest();
        let type_id = manifest.main_component_type_id.clone();
        let mut template = ComponentTemplate::new(type_id.clone(), None);
        for index in 0..64 {
            let node = TemplateNodeDefinition {
                type_id: type_id.clone(),
                body_property: None,
                raw_comment_string: Some(format!("node {index}")),
                ..Default::default()
            };
            let parent = template.add_root_node_back(node.clone());
            template.add_child_back(parent.get_template_node_id(), node);
        }
        manifest.components.get_mut(&type_id).unwrap().template = Some(template);
        manifest
    }

    #[test]
    fn initial_server_manifest_wire_roundtrip_does_not_reload_template() {
        let manifest = manifest_with_template();
        // A clone retains the HashMap seed and misses the server roundtrip:
        // decoding reconstructs node/child maps with independent iteration order.
        let wire = rmp_serde::to_vec(&manifest).unwrap();
        let incoming = rmp_serde::from_slice(&wire).unwrap();
        let mut orm = PaxManifestORM::new(manifest);

        orm.set_initial_server_manifest(incoming).unwrap();

        assert!(orm.manifest_loaded_from_server.get());
        assert_eq!(orm.get_manifest_version().get(), 0);
        assert!(orm.take_reload_queue().is_empty());
    }

    #[test]
    fn first_snapshot_distinguishes_a_real_one_ulp_edit_from_a_codec_roundtrip() {
        fn with_opacity(opacity: f64) -> PaxManifest {
            let mut manifest = create_basic_manifest();
            let component = manifest.components.values_mut().next().unwrap();
            component.settings = Some(vec![SettingsBlockElement::SelectorBlock(
                Token::new_without_location(".button".into()),
                LiteralBlockDefinition::new(vec![pax_manifest::SettingElement::Setting(
                    Token::new_without_location("opacity".into()),
                    ValueDefinition::LiteralValue(PaxValue::Numeric(opacity.into())),
                )]),
            )]);
            manifest
        }

        // The website has this exact gradient stop. The cartridge embeds JSON,
        // whereas the design server sends the original f64 through MessagePack.
        let value: f64 = 230.0 / 255.0;
        let cartridge = serde_json::to_string(&with_opacity(value)).unwrap();
        for (incoming, changed) in [(value, false), (f64::from_bits(value.to_bits() + 1), true)] {
            let wire = rmp_serde::to_vec(&with_opacity(incoming)).unwrap();
            let mut orm = PaxManifestORM::new(serde_json::from_str(&cartridge).unwrap());
            orm.set_initial_server_manifest(rmp_serde::from_slice(&wire).unwrap())
                .unwrap();
            assert!(orm.manifest_loaded_from_server.get());
            assert_eq!(orm.get_manifest_version().get(), usize::from(changed));
            assert_eq!(orm.take_reload_queue().contains(&ReloadType::Tree), changed);
        }
    }

    #[test]
    fn initial_server_manifest_changed_template_still_reloads() {
        for change_order in [false, true] {
            let manifest = manifest_with_template();
            let wire = rmp_serde::to_vec(&manifest).unwrap();
            let mut incoming: PaxManifest = rmp_serde::from_slice(&wire).unwrap();
            let template = incoming
                .components
                .get_mut(&manifest.main_component_type_id)
                .unwrap()
                .template
                .as_mut()
                .unwrap();
            if change_order {
                let root = template.get_root();
                template.move_node(
                    &root[0],
                    pax_manifest::NodeLocation::new(
                        manifest.main_component_type_id.clone(),
                        pax_manifest::TreeLocation::Root,
                        pax_manifest::TreeIndexPosition::Bottom,
                    ),
                );
            } else {
                template.get_nodes_mut()[0].raw_comment_string = Some("changed".into());
            }
            let mut orm = PaxManifestORM::new(manifest);
            orm.set_initial_server_manifest(incoming).unwrap();
            assert_eq!(orm.get_manifest_version().get(), 1);
            assert!(orm.take_reload_queue().contains(&ReloadType::Tree));
        }
    }

    #[test]
    fn initial_server_manifest_with_newer_state_queues_tree_reload() {
        let mut server_manifest = create_basic_manifest();
        let type_id = server_manifest.main_component_type_id.clone();
        server_manifest
            .components
            .get_mut(&type_id)
            .unwrap()
            .module_path = "updated_module_path".to_string();

        let mut orm = PaxManifestORM::new(create_basic_manifest());
        orm.set_initial_server_manifest(server_manifest).unwrap();

        assert!(orm.manifest_loaded_from_server.get());
        assert_eq!(orm.get_manifest_version().get(), 1);
        let reload_queue = orm.take_reload_queue();
        assert!(reload_queue.contains(&ReloadType::Tree));
    }

    #[test]
    fn incompatible_server_manifest_does_not_replace_live_cartridge_manifest() {
        let mut server_manifest = create_basic_manifest();
        let added_type_id = TypeId::build_singleton("Component2", Some("Component2"));
        server_manifest.components.insert(
            added_type_id.clone(),
            ComponentDefinition {
                has_root_initializer: false,
                defaults: Vec::new(),
                default_source: None,
                document: None,
                type_id: added_type_id,
                is_main_component: false,
                is_primitive: false,
                is_struct_only_component: false,
                module_path: "module_path".to_string(),
                primitive_instance_import_path: None,
                template: None,
                settings: None,
                timelines: vec![],
                camera: None,
                route_branch: None,
            },
        );

        let mut orm = PaxManifestORM::new(create_basic_manifest());
        let err = orm
            .set_initial_server_manifest(server_manifest)
            .unwrap_err();

        assert!(err.to_string().contains("different cartridge generation"));
        assert!(!orm.manifest_loaded_from_server.get());
        assert_eq!(orm.get_manifest_version().get(), 0);
        assert!(orm.take_reload_queue().is_empty());
        assert_eq!(orm.get_manifest().components.len(), 1);
    }

    #[test]
    fn changed_type_table_does_not_replace_live_cartridge_manifest() {
        let mut server_manifest = create_basic_manifest();
        let component_type_id = server_manifest.main_component_type_id.clone();
        server_manifest.type_table.insert(
            component_type_id.clone(),
            TypeDefinition {
                type_id: component_type_id,
                ..Default::default()
            },
        );

        let mut orm = PaxManifestORM::new(create_basic_manifest());
        let err = orm
            .set_initial_server_manifest(server_manifest)
            .unwrap_err();

        assert!(err.to_string().contains("different cartridge generation"));
        assert!(!orm.manifest_loaded_from_server.get());
        assert!(orm.take_reload_queue().is_empty());
    }

    #[test]
    fn internally_inconsistent_server_manifest_is_rejected() {
        let mut server_manifest = create_basic_manifest();
        let main_type_id = server_manifest.main_component_type_id.clone();
        let missing_type_id = TypeId::build_singleton("MissingRow", Some("MissingRow"));
        let mut template = ComponentTemplate::new(main_type_id.clone(), None);
        template.add(TemplateNodeDefinition {
            type_id: missing_type_id,
            control_flow_settings: None,
            settings: Some(vec![]),
            selector_info: Default::default(),
            body_property: None,
            raw_comment_string: None,
        });
        server_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .template = Some(template);

        let mut orm = PaxManifestORM::new(create_basic_manifest());
        let err = orm
            .set_initial_server_manifest(server_manifest)
            .unwrap_err();

        assert!(err.to_string().contains("references missing component"));
        assert!(!orm.manifest_loaded_from_server.get());
        assert!(orm.take_reload_queue().is_empty());
    }

    #[test]
    fn template_update_cannot_reference_component_missing_from_live_cartridge() {
        let manifest = create_basic_manifest();
        let main_type_id = manifest.main_component_type_id.clone();
        let missing_type_id = TypeId::build_singleton("MissingRow", Some("MissingRow"));
        let mut template = ComponentTemplate::new(main_type_id.clone(), None);
        template.add(TemplateNodeDefinition {
            type_id: missing_type_id,
            control_flow_settings: None,
            settings: Some(vec![]),
            selector_info: Default::default(),
            body_property: None,
            raw_comment_string: None,
        });

        let mut orm = PaxManifestORM::new(manifest);
        let err = orm
            .replace_template(main_type_id, template, vec![], vec![], None)
            .unwrap_err();

        assert!(err.contains("references missing component"));
        assert_eq!(orm.get_manifest_version().get(), 0);
        assert!(orm.take_reload_queue().is_empty());
    }

    #[test]
    fn template_update_targeting_missing_component_is_rejected() {
        let manifest = create_basic_manifest();
        let missing_type_id = TypeId::build_singleton("MissingComponent", Some("MissingComponent"));
        let template = ComponentTemplate::new(missing_type_id.clone(), None);
        let mut orm = PaxManifestORM::new(manifest);

        let err = orm
            .replace_template(missing_type_id, template, vec![], vec![], None)
            .unwrap_err();

        assert!(err.contains("targets missing component"));
        assert_eq!(orm.get_manifest_version().get(), 0);
        assert!(orm.take_reload_queue().is_empty());
    }

    #[test]
    fn generated_handler_argument_type_is_part_of_runtime_abi_identity() {
        let mut click_manifest = create_basic_manifest();
        let main_type_id = click_manifest.main_component_type_id.clone();
        click_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .settings = Some(vec![handler("click", "self.handle_event")]);
        let mut tick_manifest = click_manifest.clone();
        tick_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .settings = Some(vec![handler("tick", "self.handle_event")]);

        assert_ne!(
            runtime_abi_identity(&click_manifest).unwrap(),
            runtime_abi_identity(&tick_manifest).unwrap()
        );
    }

    #[test]
    fn template_update_cannot_introduce_uncompiled_handler_descriptor() {
        let manifest = create_basic_manifest();
        let main_type_id = manifest.main_component_type_id.clone();
        let template = ComponentTemplate::new(main_type_id.clone(), None);
        let mut orm = PaxManifestORM::new(manifest);

        let err = orm
            .replace_template(
                main_type_id,
                template,
                vec![handler("click", "self.handle_click")],
                vec![],
                None,
            )
            .unwrap_err();

        assert!(err.contains("requires different runtime descriptors"));
        assert_eq!(orm.get_manifest_version().get(), 0);
        assert!(orm.take_reload_queue().is_empty());
    }

    #[test]
    fn order_between_distinct_handler_names_is_not_part_of_runtime_abi_identity() {
        let mut compiled_manifest = create_basic_manifest();
        let main_type_id = compiled_manifest.main_component_type_id.clone();
        let compiled_settings = vec![
            handler("click", "self.handle_click"),
            handler("tick", "self.handle_tick"),
        ];
        compiled_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .settings = Some(compiled_settings);

        let reordered_settings = vec![
            handler("tick", "self.handle_tick"),
            handler("click", "self.handle_click"),
        ];
        let mut reordered_manifest = compiled_manifest.clone();
        reordered_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .settings = Some(reordered_settings.clone());

        assert_eq!(
            runtime_abi_identity(&compiled_manifest).unwrap(),
            runtime_abi_identity(&reordered_manifest).unwrap()
        );
    }

    #[test]
    fn duplicate_after_first_handler_match_is_not_part_of_runtime_abi_identity() {
        let mut compiled_manifest = create_basic_manifest();
        let main_type_id = compiled_manifest.main_component_type_id.clone();
        compiled_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .settings = Some(vec![handler("click", "self.handle_click")]);

        let duplicate_settings = vec![
            handler("click", "self.handle_click"),
            handler("click", "self.handle_click"),
        ];
        let mut duplicate_manifest = compiled_manifest.clone();
        duplicate_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .settings = Some(duplicate_settings.clone());

        assert_eq!(
            runtime_abi_identity(&compiled_manifest).unwrap(),
            runtime_abi_identity(&duplicate_manifest).unwrap()
        );
    }

    #[test]
    fn conflicting_duplicate_order_is_part_of_runtime_abi_identity() {
        let mut compiled_manifest = create_basic_manifest();
        let main_type_id = compiled_manifest.main_component_type_id.clone();
        let compiled_settings = vec![
            handler("click", "self.handle_event"),
            handler("tick", "self.handle_event"),
        ];
        compiled_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .settings = Some(compiled_settings);

        let reordered_settings = vec![
            handler("tick", "self.handle_event"),
            handler("click", "self.handle_event"),
        ];
        let mut reordered_manifest = compiled_manifest.clone();
        reordered_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .settings = Some(reordered_settings.clone());

        assert_ne!(
            runtime_abi_identity(&compiled_manifest).unwrap(),
            runtime_abi_identity(&reordered_manifest).unwrap()
        );

        let mut orm = PaxManifestORM::new(compiled_manifest);
        let err = orm
            .replace_template(
                main_type_id.clone(),
                ComponentTemplate::new(main_type_id, None),
                reordered_settings,
                vec![],
                None,
            )
            .unwrap_err();

        assert!(err.contains("requires different runtime descriptors"));
        assert_eq!(orm.get_manifest_version().get(), 0);
        assert!(orm.take_reload_queue().is_empty());
    }

    #[test]
    fn later_conflicting_duplicate_is_part_of_runtime_abi_identity() {
        let mut compiled_manifest = create_basic_manifest();
        let main_type_id = compiled_manifest.main_component_type_id.clone();
        compiled_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .settings = Some(vec![handler("click", "self.handle_event")]);

        let conflicting_settings = vec![
            handler("click", "self.handle_event"),
            handler("tick", "self.handle_event"),
        ];
        let mut conflicting_manifest = compiled_manifest.clone();
        conflicting_manifest
            .components
            .get_mut(&main_type_id)
            .unwrap()
            .settings = Some(conflicting_settings.clone());

        assert_ne!(
            runtime_abi_identity(&compiled_manifest).unwrap(),
            runtime_abi_identity(&conflicting_manifest).unwrap()
        );

        let mut orm = PaxManifestORM::new(compiled_manifest);
        let err = orm
            .replace_template(
                main_type_id.clone(),
                ComponentTemplate::new(main_type_id, None),
                conflicting_settings,
                vec![],
                None,
            )
            .unwrap_err();

        assert!(err.contains("requires different runtime descriptors"));
        assert_eq!(orm.get_manifest_version().get(), 0);
        assert!(orm.take_reload_queue().is_empty());
    }
}
