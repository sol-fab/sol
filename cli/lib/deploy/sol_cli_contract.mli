type mode =
  | Check
  | Apply

val report
  :  ?echo:bool
  -> workspace:string
  -> registry_url:string
  -> mode:mode
  -> unit
  -> (unit, string) result

val report_projection
  :  ?echo:bool
  -> registry_url:string
  -> mode:mode
  -> Yojson.Safe.t
  -> (unit, string) result

val plan_report : workspace:string -> registry_url:string option -> (unit, string) result

val reconciliation_targets
  :  kafka:Sol_cli_resource_binding.kafka
  -> Sol_cli_deployment_plan.service_spec list
  -> (string * string option * bool) list

val reconcile_in_destination
  :  ctx:Sol_cli_kube_destination.context
  -> kafka:Sol_cli_resource_binding.kafka
  -> secret_name:string option
  -> consumer:bool
  -> namespace:string
  -> image:string
  -> projection:string
  -> (unit, string) result
