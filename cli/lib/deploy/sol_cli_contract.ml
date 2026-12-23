open Result.Syntax

type mode =
  | Check
  | Apply

let reconcile_events ~net ~clock ~registry_url ~mode events =
  let messages = ref [] in
  let failures = ref [] in
  List.iter
    (fun (event : Kafka_service.Contract.event) ->
       let result =
         match mode with
         | Check ->
           Kafka_service.Schema.check_schema
             ~net
             ~clock
             ~registry_url
             ~topic_name:event.topic
             ~schema:event.schema
             ()
           |> Result.map (fun () ->
             Printf.sprintf "contract %s: compatible" event.module_name)
         | Apply ->
           Kafka_service.Schema.register_schema
             ~net
             ~clock
             ~registry_url
             ~topic_name:event.topic
             ~schema:event.schema
             ()
           |> Result.map (fun id ->
             Printf.sprintf "contract %s: registered (schema id %d)" event.module_name id)
       in
       match result with
       | Ok message -> messages := message :: !messages
       | Error error ->
         failures
         := Printf.sprintf
              "contract %s: %s"
              event.module_name
              (Kafka_service.error_to_string error)
            :: !failures)
    events;
  List.rev !messages, List.rev !failures
;;

let reconcile_projection_events ~mode ~registry_url projection =
  let* events = Sol_cli_contract_projection.events_of_projection projection in
  Ok
    (Eio_main.run (fun env ->
       reconcile_events ~net:env#net ~clock:env#clock ~registry_url ~mode events))
;;

let report_reconciliation ?(echo = true) (messages, failures) =
  if echo then List.iter (fun message -> Sol_cli_report.app "%s" message) messages;
  match failures with
  | [] -> Ok ()
  | failures -> Error (String.concat "\n" failures)
;;

let report_projection ?(echo = true) ~registry_url ~mode projection =
  let* outcome = reconcile_projection_events ~mode ~registry_url projection in
  report_reconciliation ~echo outcome
;;

let report ?(echo = true) ~workspace ~registry_url ~mode () =
  let* projection = Sol_cli_contract_projection.of_workspace ~root:workspace in
  report_projection ~echo ~registry_url ~mode projection
;;

let print_declared_events events =
  List.iter
    (fun ((dir : string), (event : Sol_cli_toml.event_decl)) ->
       let key =
         match event.key_field with
         | None -> "(unkeyed)"
         | Some field -> field
       in
       Sol_cli_report.app
         "  - %s  %s  topic %s  partitions %d  key %s\n"
         dir
         event.name
         event.topic
         event.partitions
         key)
    events
;;

let plan_report ~workspace ~registry_url =
  (match Sol_cli_workspace_scan.discover_events ~root:workspace () with
   | Error error ->
     Sol_cli_report.warn
       "warning: could not read the declared contract: %s"
       (Sol_cli_toml.parse_error_to_string error)
   | Ok [] -> ()
   | Ok events ->
     Sol_cli_report.app "\nContract (declared):";
     print_declared_events events);
  (match Option.value registry_url ~default:"" with
   | "" ->
     Sol_cli_report.app
       "  registry: not observed (no SCHEMA_REGISTRY_URL; a private registry is only \
        reachable from the destination, and `sol deploy` reconciles it there)\n"
   | registry_url ->
     (match Sol_cli_contract_projection.of_workspace ~root:workspace with
      | Error error -> Sol_cli_report.app "  registry: not observed -- %s" error
      | Ok projection ->
        (match reconcile_projection_events ~mode:Check ~registry_url projection with
         | Error error -> Sol_cli_report.app "  registry: not observed -- %s" error
         | Ok (messages, failures) ->
           List.iter (fun line -> Sol_cli_report.app "  %s" line) (messages @ failures))));
  Ok ()
;;

let kafka_secret_name (spec : Sol_cli_deployment_plan.service_spec) =
  let transport = Sol_cli_manifest.kafka_transport_of_config spec.config in
  let keys = Sol_cli_manifest.kafka_required_secret_keys transport in
  List.find_map
    (fun key ->
       match List.assoc_opt key spec.secret_sources with
       | Some (Sol_cli_manifest.Target_kafka { secret }) -> Some secret
       | Some (Provider _) -> None
       | Some (External _) ->
         Some
           (Sol_cli_manifest.external_secret_name
              (Sol_cli_kubernetes_name.k8s_name_to_string spec.k8s_name))
       | Some Sol_managed | None -> None)
    keys
;;

let reconciliation_targets ~kafka services =
  let namespaces =
    services
    |> List.map (fun (spec : Sol_cli_deployment_plan.service_spec) ->
      Sol_cli_deployment_plan.namespace_to_string spec.namespace)
    |> List.sort_uniq String.compare
  in
  let namespace_of (spec : Sol_cli_deployment_plan.service_spec) =
    Sol_cli_deployment_plan.namespace_to_string spec.namespace
  in
  let consumers =
    services
    |> List.filter (fun (spec : Sol_cli_deployment_plan.service_spec) ->
      spec.consumes_kafka)
  in
  let consumer_with_secret =
    services
    |> List.find_map (fun (spec : Sol_cli_deployment_plan.service_spec) ->
      if spec.consumes_kafka
      then kafka_secret_name spec |> Option.map (fun secret -> namespace_of spec, secret)
      else None)
  in
  let first_consumer_namespace =
    match consumers with
    | [] -> None
    | spec :: _ -> Some (namespace_of spec)
  in
  match namespaces with
  | [] -> []
  | first_namespace :: _ ->
    (match
       Sol_cli_manifest.kafka_transport_of_config
         (Sol_cli_resource_binding.kafka_config kafka)
     with
     | Sol_cli_manifest.Plaintext -> [ first_namespace, None, consumers <> [] ]
     | Sol_cli_manifest.Sasl_ssl ->
       (match consumer_with_secret, first_consumer_namespace with
        | Some (namespace, secret), _ -> [ namespace, Some secret, true ]
        | None, Some namespace -> [ namespace, None, true ]
        | None, None -> [ first_namespace, None, false ]))
;;

let reconcile_in_destination
      ~ctx
      ~kafka
      ~secret_name
      ~consumer
      ~namespace
      ~image
      ~projection
  =
  (* The Job consumes the same resolved selection and delivered Secret as workload
     rendering. It reads only the keys the transport requires, never every key in the
     Secret. *)
  let kafka_config = Sol_cli_resource_binding.kafka_config kafka in
  let transport = Sol_cli_manifest.kafka_transport_of_config kafka_config in
  let* () =
    if not consumer
    then Ok ()
    else (
      match transport with
      | Sol_cli_manifest.Plaintext -> Ok ()
      | Sol_cli_manifest.Sasl_ssl ->
        (match secret_name with
         | None ->
           Error
             "the target's Kafka transport requires a delivered credential Secret, but \
              the plan resolved none"
         | Some secret_name ->
           Sol_cli_secret.verify_required_keys
             ~ctx
             ~namespace
             ~secret_name
             ~required_keys:(Sol_cli_manifest.kafka_required_secret_keys transport)
             ()))
  in
  match
    Sol_cli_migration_job.submit_contract
      ~ctx
      ~namespace
      ~name_prefix:"sol-contract"
      ~label:"contract"
      ~files:[ "projection.json", projection ]
      (fun ~name ~configmap_name ->
         Sol_cli_manifest.contract_job_doc
           ~cluster_env:(kafka_config @ Sol_cli_manifest.telemetry_env)
           ~secret_name
           ~name
           ~namespace
           ~image
           ~command:[ "/usr/local/bin/sol" ]
           ~args:
             [ "contract"; "apply"; "--projection"; "/etc/sol/contract/projection.json" ]
           ~projection_configmap:configmap_name)
  with
  | Error e -> Error ("could not start the contract reconciliation Job: " ^ e)
  | Ok job ->
    (match Sol_cli_migration_job.wait ~ctx ~interval_s:2. ~attempts:150 job with
     | Succeeded ->
       let* () = Sol_cli_migration_job.cleanup ~ctx job in
       Sol_cli_report.app "Contract: reconciled in the destination with image %s." image;
       Ok ()
     | Failed ->
       Sol_cli_migration_job.evidence ~ctx job
       |> Option.iter (Sol_cli_report.err "\ncontract reconciliation Job evidence:\n%s");
       Error
         (Printf.sprintf
            "the contract reconciliation Job failed; it is kept for inspection:\n\
            \  kubectl logs job/%s -n %s\n\
             No workload was rolled out."
            job.job_name
            namespace)
     | Unstartable { reason; detail } ->
       Sol_cli_migration_job.evidence ~ctx job
       |> Option.iter (Sol_cli_report.err "\ncontract reconciliation Job evidence:\n%s");
       Error
         (Printf.sprintf
            "the contract reconciliation Job could not start (%s%s); it is kept for \
             inspection:\n\
            \  kubectl logs job/%s -n %s\n\
             No workload was rolled out."
            reason
            (match detail with
             | Some detail -> ": " ^ detail
             | None -> "")
            job.job_name
            namespace)
     | Timed_out seconds ->
       Error
         (Printf.sprintf
            "the contract reconciliation Job did not finish within %.0fs; it is kept for \
             inspection:\n\
            \  kubectl logs job/%s -n %s\n\
             No workload was rolled out."
            seconds
            job.job_name
            namespace))
;;
