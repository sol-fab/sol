let of_events (events : Sol_cli_toml.event_decl list) =
  events
  |> List.map (fun (event : Sol_cli_toml.event_decl) ->
    { Kafka_service.Contract.module_name = event.name
    ; topic = event.topic
    ; partitions = event.partitions
    ; schema = event.schema
    })
  |> Kafka_service.Contract.projection_events
;;

let of_contracts (contracts : Sol_cli_workspace_scan.contract list) =
  contracts
  |> List.concat_map (fun (contract : Sol_cli_workspace_scan.contract) -> contract.events)
  |> of_events
;;

let of_workspace ~root =
  match Sol_cli_workspace_scan.discover_contracts ~root () with
  | Error error -> Error (Sol_cli_toml.parse_error_to_string error)
  | Ok contracts -> Ok (of_contracts contracts)
;;

let event_of_json = function
  | `Assoc fields ->
    let text name =
      match List.assoc_opt name fields with
      | Some (`String value) -> Ok value
      | Some _ -> Error (Printf.sprintf "contract event field %S must be a string" name)
      | None -> Error (Printf.sprintf "contract event is missing %S" name)
    in
    let integer name =
      match List.assoc_opt name fields with
      | Some (`Int value) -> Ok value
      | Some _ -> Error (Printf.sprintf "contract event field %S must be an integer" name)
      | None -> Error (Printf.sprintf "contract event is missing %S" name)
    in
    let open Result.Syntax in
    let* module_name = text "module" in
    let* topic = text "topic" in
    let* partitions = integer "partitions" in
    let* schema = text "schema" in
    Ok { Kafka_service.Contract.module_name; topic; partitions; schema }
  | _ -> Error "contract event must be a JSON object"
;;

let events_of_projection = function
  | `Assoc fields ->
    let open Result.Syntax in
    let* () =
      match List.assoc_opt "version" fields with
      | Some (`Int 1) -> Ok ()
      | Some _ -> Error "contract projection version must be 1"
      | None -> Error "contract projection is missing version"
    in
    let* events =
      match List.assoc_opt "events" fields with
      | Some (`List events) -> Ok events
      | Some _ -> Error "contract projection events must be an array"
      | None -> Error "contract projection is missing events"
    in
    let rec parse acc = function
      | [] -> Ok (List.rev acc)
      | event :: rest ->
        let* event = event_of_json event in
        parse (event :: acc) rest
    in
    parse [] events
  | _ -> Error "contract projection must be a JSON object"
;;
