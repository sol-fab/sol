open Yojson.Safe.Util

let failf format = Printf.ksprintf (fun message -> raise (Failure message)) format

exception Fixture_not_implemented of string

let contains_substring ~needle haystack =
  let needle_len = String.length needle in
  let haystack_len = String.length haystack in
  let rec loop index =
    if index + needle_len > haystack_len
    then false
    else if String.sub haystack index needle_len = needle
    then true
    else loop (index + 1)
  in
  needle_len = 0 || loop 0
;;

let hex_of_bytes bytes =
  let buffer = Buffer.create (Bytes.length bytes * 2) in
  Bytes.iter
    (fun character ->
       Buffer.add_string buffer (Printf.sprintf "%02x" (Char.code character)))
    bytes;
  Buffer.contents buffer
;;

let hex_value character =
  match character with
  | '0' .. '9' -> Char.code character - Char.code '0'
  | 'a' .. 'f' -> Char.code character - Char.code 'a' + 10
  | 'A' .. 'F' -> Char.code character - Char.code 'A' + 10
  | _ -> failf "invalid hex character %C" character
;;

let bytes_of_hex value =
  if String.length value mod 2 <> 0 then failf "odd hex length";
  let result = Bytes.create (String.length value / 2) in
  for index = 0 to Bytes.length result - 1 do
    let high = hex_value value.[index * 2] in
    let low = hex_value value.[(index * 2) + 1] in
    Bytes.set result index (Char.chr ((high lsl 4) lor low))
  done;
  result
;;

let rec json_equal left right =
  match left, right with
  | `Assoc left_fields, `Assoc right_fields ->
    List.length left_fields = List.length right_fields
    && List.for_all
         (fun (key, left_value) ->
            match List.assoc_opt key right_fields with
            | Some right_value -> json_equal left_value right_value
            | None -> false)
         left_fields
  | `List left_values, `List right_values ->
    List.length left_values = List.length right_values
    && List.for_all2 json_equal left_values right_values
  | left, right -> left = right
;;

let json_field name value =
  match value with
  | `Assoc fields ->
    (match List.assoc_opt name fields with
     | Some value -> value
     | None -> failf "missing JSON field %S" name)
  | _ -> failf "expected a JSON object for field %S" name
;;

let string_field name value =
  match json_field name value with
  | `String value -> value
  | _ -> failf "JSON field %S must be a string" name
;;

let string_map value =
  match value with
  | `Assoc fields ->
    List.map
      (fun (key, value) ->
         match value with
         | `String value -> key, value
         | _ -> failf "JSON map value for %S must be a string" key)
      fields
  | _ -> failf "expected a JSON object"
;;

let sorted_assoc fields =
  List.sort (fun (left, _) (right, _) -> String.compare left right) fields
;;

let expect_entries actual expected what =
  let actual = sorted_assoc actual in
  let expected = sorted_assoc expected in
  if actual <> expected
  then
    failf
      "%s differ: [%s] != [%s]"
      what
      (String.concat ", " (List.map (fun (k, v) -> k ^ "=" ^ v) actual))
      (String.concat ", " (List.map (fun (k, v) -> k ^ "=" ^ v) expected))
;;

(* ------------------------------------------------------------------ *)
(* Metric vocabulary and emitted-family checks                         *)
(* ------------------------------------------------------------------ *)

type metric_sample =
  { metric_name : string
  ; metric_labels : (string * string) list
  }

type parsed_metrics =
  { metric_types : (string * string) list
  ; metric_samples : metric_sample list
  }

let parse_label_pairs text =
  let text = String.trim text in
  if text = ""
  then []
  else
    String.split_on_char ',' text
    |> List.map (fun pair ->
      let pair = String.trim pair in
      match String.index_opt pair '=' with
      | Some index ->
        let label = String.sub pair 0 index |> String.trim in
        let value =
          String.sub pair (index + 1) (String.length pair - index - 1) |> String.trim
        in
        let value =
          if
            String.length value >= 2
            && value.[0] = '"'
            && value.[String.length value - 1] = '"'
          then String.sub value 1 (String.length value - 2)
          else value
        in
        label, value
      | None -> failf "malformed metric label %S" pair)
    |> sorted_assoc
;;

let parse_type_line line =
  let prefix = "# TYPE " in
  if
    String.length line >= String.length prefix
    && String.sub line 0 (String.length prefix) = prefix
  then (
    let rest =
      String.sub line (String.length prefix) (String.length line - String.length prefix)
      |> String.trim
    in
    match String.split_on_char ' ' rest |> List.filter (fun part -> part <> "") with
    | [ name; kind ] -> Some (name, kind)
    | _ -> failf "malformed TYPE line %S" line)
  else None
;;

let parse_sample_line line =
  let line = String.trim line in
  if line = "" || line.[0] = '#'
  then None
  else (
    let brace = String.index_opt line '{' in
    let space = String.index_opt line ' ' in
    let name_end =
      match brace, space with
      | Some brace, Some space -> min brace space
      | Some brace, None -> brace
      | None, Some space -> space
      | None, None -> failf "metric sample line has no value: %S" line
    in
    let name = String.sub line 0 name_end in
    let metric_labels =
      match brace with
      | Some brace when brace = name_end ->
        (match String.index_from_opt line (brace + 1) '}' with
         | Some close ->
           parse_label_pairs (String.sub line (brace + 1) (close - brace - 1))
         | None -> failf "metric sample has no closing brace: %S" line)
      | _ -> []
    in
    Some { metric_name = name; metric_labels })
;;

let parse_metrics text =
  let metric_types = ref [] in
  let metric_samples = ref [] in
  List.iter
    (fun line ->
       match parse_type_line line with
       | Some entry -> metric_types := entry :: !metric_types
       | None ->
         (match parse_sample_line line with
          | Some sample -> metric_samples := sample :: !metric_samples
          | None -> ()))
    (String.split_on_char '\n' text);
  { metric_types = List.rev !metric_types; metric_samples = List.rev !metric_samples }
;;

let check_vocabulary_reference data =
  let reference = string_field "vocabulary_fixture" data in
  if reference <> "metrics.vocabulary"
  then failf "fixture references vocabulary %S, expected metrics.vocabulary" reference
;;

let metric_label_values metric =
  match List.assoc_opt "label_values" (to_assoc metric) with
  | None -> []
  | Some (`Assoc fields) ->
    List.map
      (fun (label, values) ->
         let values =
           match values with
           | `List values -> List.map to_string values
           | _ -> failf "metric label_values for %S must be a list" label
         in
         label, values)
      fields
  | Some _ -> failf "metric label_values must be an object"
;;

let metrics_for_capability vocabulary ~capability ~requirement =
  json_field "metrics" vocabulary
  |> to_list
  |> List.filter (fun metric ->
    string_field "capability" metric = capability
    && string_field "requirement" metric = requirement)
;;

let check_emitted_metrics
      ?route_fallback
      ?matched_route
      ?(unmatched_routes = [])
      parsed
      metrics
  =
  List.iter
    (fun metric ->
       let name = string_field "name" metric in
       let kind = string_field "type" metric in
       let declared_kind = List.assoc_opt name parsed.metric_types in
       if declared_kind <> Some kind
       then
         failf
           "metric %s type was %S, expected %S"
           name
           (Option.value declared_kind ~default:"missing")
           kind;
       let samples =
         match kind with
         | "histogram" ->
           List.filter
             (fun sample -> sample.metric_name = name ^ "_count")
             parsed.metric_samples
         | _ ->
           List.filter (fun sample -> sample.metric_name = name) parsed.metric_samples
       in
       if samples = [] then failf "metric %s was not emitted" name;
       let expected_labels =
         json_field "labels" metric
         |> to_list
         |> List.map to_string
         |> List.sort String.compare
       in
       List.iter
         (fun sample ->
            let actual_labels =
              List.map fst sample.metric_labels |> List.sort String.compare
            in
            if actual_labels <> expected_labels
            then
              failf
                "metric %s labels were [%s], expected [%s]"
                name
                (String.concat ", " actual_labels)
                (String.concat ", " expected_labels))
         samples;
       List.iter
         (fun (label, allowed_values) ->
            let observed =
              List.filter_map
                (fun sample -> List.assoc_opt label sample.metric_labels)
                samples
            in
            if observed = [] then failf "metric %s did not emit label %s" name label;
            List.iter
              (fun value ->
                 if not (List.mem value allowed_values)
                 then
                   failf "metric %s label %s emitted disallowed value %S" name label value)
              observed;
            let seen = List.sort_uniq String.compare observed in
            let expected = List.sort String.compare allowed_values in
            if seen <> expected
            then
              failf
                "metric %s label %s values were [%s], expected [%s]"
                name
                label
                (String.concat ", " seen)
                (String.concat ", " expected))
         (metric_label_values metric);
       match route_fallback, matched_route with
       | Some fallback, Some matched when List.mem "route" expected_labels ->
         let routes =
           List.map (fun sample -> List.assoc "route" sample.metric_labels) samples
         in
         if not (List.mem fallback routes)
         then failf "metric %s did not emit route fallback %S" name fallback;
         if not (List.mem matched routes)
         then failf "metric %s did not emit matched route %S" name matched;
         List.iter
           (fun route ->
              if List.mem route unmatched_routes
              then
                failf "metric %s used raw unmatched path %S as its route label" name route)
           routes
       | _ -> ())
    metrics;
  Printf.sprintf
    "%d required metric families emitted with canonical labels"
    (List.length metrics)
;;

(* ------------------------------------------------------------------ *)
(* Environment-totaling helpers                                       *)
(* ------------------------------------------------------------------ *)

let taxonomy_vars = List.map fst Sol_obs.taxonomy

let with_taxonomy_env env f =
  let saved = List.map (fun name -> name, Sys.getenv_opt name) taxonomy_vars in
  List.iter (fun name -> Unix.putenv name "") taxonomy_vars;
  List.iter (fun (name, value) -> Unix.putenv name value) env;
  let restore () =
    List.iter
      (fun (name, value) -> Unix.putenv name (Option.value value ~default:""))
      saved
  in
  match f () with
  | result ->
    restore ();
    result
  | exception exn ->
    restore ();
    raise exn
;;

let env_of_fixture data = data |> json_field "given" |> json_field "env" |> string_map

let labels_of_env () =
  Sol_obs.identity () |> List.map (fun (label, value) -> label, value) |> sorted_assoc
;;

let expected_labels data =
  data |> json_field "expect" |> json_field "labels" |> string_map |> sorted_assoc
;;

let identity_projected_labels data =
  let env = env_of_fixture data in
  let expected = expected_labels data in
  let actual = with_taxonomy_env env labels_of_env in
  expect_entries actual expected "identity labels";
  "all six identity labels are present"
;;

let identity_service_precedence data =
  let given = json_field "given" data in
  let env = given |> json_field "env" |> string_map in
  let fallback = string_field "fallback_service" given in
  let expected = data |> json_field "expect" |> json_field "service" |> to_string in
  let actual =
    with_taxonomy_env env (fun () -> Sol_obs.service_name ~default:fallback ())
  in
  if actual <> expected then failf "service was %S, expected %S" actual expected;
  "SOL_SERVICE wins over the fallback"
;;

let identity_env_absent data =
  let env = env_of_fixture data in
  let expected = expected_labels data in
  let actual = with_taxonomy_env env labels_of_env in
  expect_entries actual expected "identity labels without SOL_ENV";
  if List.mem_assoc "env" actual then failf "env label is present without SOL_ENV";
  "SOL_ENV is absent when no target resolves"
;;

(* ------------------------------------------------------------------ *)
(* Pure Kafka vectors                                                 *)
(* ------------------------------------------------------------------ *)

let kafka_wire_round_trip data =
  let cases = data |> json_field "cases" |> to_list in
  List.iter
    (fun entry ->
       let schema_id = entry |> json_field "schema_id" |> to_int in
       let json = entry |> json_field "json" |> to_string in
       let expected_hex = entry |> json_field "frame_hex" |> to_string in
       let frame =
         Kafka_service.Confluent_wire.encode ~schema_id (Yojson.Safe.from_string json)
       in
       if hex_of_bytes frame <> expected_hex
       then failf "schema %d: encoded frame differs" schema_id;
       match Kafka_service.Confluent_wire.decode frame with
       | Ok (id, payload) ->
         if id <> schema_id || payload <> json
         then failf "schema %d: round trip differs" schema_id
       | Error error -> failf "schema %d: decode failed: %s" schema_id error)
    cases;
  "all wire fixtures round-trip"
;;

let kafka_wire_invalid_frames data =
  let cases = data |> json_field "cases" |> to_list in
  List.iter
    (fun entry ->
       let bytes = entry |> json_field "bytes_hex" |> to_string |> bytes_of_hex in
       let expected = entry |> json_field "error_contains" |> to_string in
       match Kafka_service.Confluent_wire.decode bytes with
       | Ok _ -> failf "invalid frame was accepted"
       | Error error ->
         if
           not
             (contains_substring
                ~needle:(String.lowercase_ascii expected)
                (String.lowercase_ascii error))
         then failf "frame error %S does not contain %S" error expected)
    cases;
  "invalid frames are rejected"
;;

let kafka_dlq_canonical_group data =
  let cases = data |> json_field "cases" |> to_list in
  List.iter
    (fun entry ->
       let source = entry |> json_field "source" |> to_string in
       let group_id = entry |> json_field "group_id" |> to_string in
       let expected = entry |> json_field "dlq_topic" |> to_string in
       let actual = Kafka_service.Dlq.dlq_topic_name ~source ~group_id in
       if actual <> expected
       then failf "DLQ for %s/%s was %S, expected %S" source group_id actual expected)
    cases;
  "canonical DLQ names match"
;;

let kafka_dlq_headers data =
  let given = json_field "given" data in
  let original_headers =
    given
    |> json_field "original_headers"
    |> string_map
    |> List.map (fun (name, value) -> name, Some value)
  in
  let decode_error = string_field "decode_error" given in
  let group_id = string_field "group_id" given in
  let raw_msg : Kafka.Consumer.message =
    { topic = "orders"
    ; partition = 0l
    ; offset = 0L
    ; key = None
    ; value = None
    ; timestamp = None
    ; headers = original_headers
    }
  in
  let relay : Kafka_service.Dlq.relay =
    Kafka_service.Dlq.decode_failure_message ~raw_msg ~decode_error ~group_id
  in
  let actual =
    relay.Kafka_service.Dlq.headers
    |> List.filter_map (fun (name, value) -> Option.map (fun value -> name, value) value)
  in
  let expected =
    data |> json_field "expect" |> json_field "header_values" |> string_map
  in
  List.iter
    (fun (name, expected_value) ->
       match List.assoc_opt name actual with
       | Some value when value = expected_value -> ()
       | Some value -> failf "DLQ header %S was %S, expected %S" name value expected_value
       | None -> failf "DLQ header %S is missing" name)
    expected;
  "DLQ headers match"
;;

(* ------------------------------------------------------------------ *)
(* Identity / telemetry / contract vectors                            *)
(* ------------------------------------------------------------------ *)

let trace_traceparent data =
  let valid = data |> json_field "valid" |> to_list in
  List.iter
    (fun entry ->
       let value = entry |> json_field "value" |> to_string in
       match Obs_trace.of_traceparent value with
       | None -> failf "traceparent %S was not parsed" value
       | Some trace ->
         if Obs_trace.to_traceparent trace <> value
         then failf "traceparent %S did not round-trip" value)
    valid;
  let invalid = data |> json_field "invalid" |> to_list in
  List.iter
    (fun entry ->
       match entry with
       | `String value ->
         if Option.is_some (Obs_trace.of_traceparent value)
         then failf "invalid traceparent %S was accepted" value
       | _ -> failf "invalid traceparent entry is not a string")
    invalid;
  "traceparent parse matches"
;;

let trace_injection data =
  let given = json_field "given" data in
  let headers =
    given
    |> json_field "headers"
    |> to_list
    |> List.map (fun pair ->
      match pair with
      | `List [ `String name; `String value ] -> name, value
      | _ -> failf "a header must be a two-string array")
  in
  let traceparent = string_field "traceparent" given in
  let trace =
    match Obs_trace.of_traceparent traceparent with
    | Some trace -> trace
    | None -> failf "fixture traceparent is not valid"
  in
  let actual = Obs_trace.inject_to_headers trace headers in
  let traceparent_count =
    List.length
      (List.filter (fun (name, _) -> String.lowercase_ascii name = "traceparent") actual)
  in
  let x_other = List.assoc_opt "x-other" actual in
  if traceparent_count <> 1 || x_other <> Some "keep"
  then
    failf
      "injected headers were [%s]"
      (String.concat ", " (List.map (fun (k, v) -> k ^ "=" ^ v) actual));
  "traceparent is injected exactly once"
;;

module Projection_event = struct
  type t = unit

  let topic_name = Kafka_service.topic_name_exn "payments.charges"

  let schema =
    {|{"type":"object","properties":{"id":{"type":"string"}},"required":["id"]}|}
  ;;

  let partitions = 3
  let key _ = Some "id"
  let encode _ = `Assoc []
  let decode _ = Ok ()
end

let contract_projection data =
  let expected = data |> json_field "expect" |> json_field "projection" in
  let actual =
    Kafka_service.Contract.projection [ "Charged", (module Projection_event) ]
  in
  if not (json_equal actual expected)
  then failf "projection differs: %s" (Yojson.Safe.to_string actual);
  "projection v1 matches"
;;

(* ------------------------------------------------------------------ *)
(* Process probes and lifecycle fixtures                              *)
(* ------------------------------------------------------------------ *)

let absolute_executable () =
  let executable = Sys.executable_name in
  if Filename.is_relative executable
  then Filename.concat (Sys.getcwd ()) executable
  else executable
;;

let free_port () =
  let fd = Unix.socket Unix.PF_INET Unix.SOCK_STREAM 0 in
  Fun.protect
    ~finally:(fun () -> Unix.close fd)
    (fun () ->
       Unix.setsockopt fd Unix.SO_REUSEADDR true;
       Unix.bind fd (Unix.ADDR_INET (Unix.inet_addr_loopback, 0));
       match Unix.getsockname fd with
       | Unix.ADDR_INET (_, port) -> port
       | _ -> failf "no TCP port")
;;

let environment_with overrides =
  let keys = List.map fst overrides in
  let kept =
    Unix.environment ()
    |> Array.to_list
    |> List.filter (fun entry ->
      match String.index_opt entry '=' with
      | Some index -> not (List.mem (String.sub entry 0 index) keys)
      | None -> true)
  in
  Array.of_list (kept @ List.map (fun (key, value) -> key ^ "=" ^ value) overrides)
;;

let spawn_probe overrides args =
  let executable = absolute_executable () in
  let argv = Array.of_list (executable :: args) in
  Unix.create_process_env
    executable
    argv
    (environment_with overrides)
    Unix.stdin
    Unix.stdout
    Unix.stderr
;;

let wait_exit ~env ~timeout pid =
  let deadline = Unix.gettimeofday () +. timeout in
  let rec loop () =
    match Unix.waitpid [ Unix.WNOHANG ] pid with
    | 0, _ ->
      if Unix.gettimeofday () >= deadline
      then None
      else (
        Eio.Time.sleep env#clock 0.05;
        loop ())
    | _, status -> Some status
    | exception Unix.Unix_error (Unix.ECHILD, _, _) -> None
  in
  loop ()
;;

let terminate ~env pid =
  (try Unix.kill pid Sys.sigterm with
   | Unix.Unix_error _ -> ());
  match wait_exit ~env ~timeout:10. pid with
  | Some _ -> ()
  | None ->
    (try Unix.kill pid Sys.sigkill with
     | Unix.Unix_error _ -> ());
    ignore (wait_exit ~env ~timeout:5. pid)
;;

let http_call env ~sw ~port ~meth path =
  let client = Cohttp_eio.Client.make ~https:None env#net in
  let uri = Uri.of_string (Printf.sprintf "http://127.0.0.1:%d%s" port path) in
  let headers = Http.Header.of_list [ "connection", "close" ] in
  let response, body = Cohttp_eio.Client.call client ~sw ~headers meth uri in
  let status = Http.Status.to_int (Http.Response.status response) in
  let content_type =
    Http.Response.headers response
    |> fun headers -> Http.Header.get headers "content-type" |> Option.value ~default:""
  in
  let body = Eio.Buf_read.(parse_exn take_all) body ~max_size:65536 in
  status, content_type, body
;;

let http_get env ~sw ~port path = http_call env ~sw ~port ~meth:`GET path

let wait_for_status ~env ~sw ~port ~path ~expected ~timeout =
  let deadline = Unix.gettimeofday () +. timeout in
  let rec loop () =
    let status =
      try
        let status, _, _ = http_get env ~sw ~port path in
        Some status
      with
      | _ -> None
    in
    match status with
    | Some status when status = expected -> true
    | _ ->
      if Unix.gettimeofday () >= deadline
      then false
      else (
        Eio.Time.sleep env#clock 0.05;
        loop ())
  in
  loop ()
;;

let with_svc_probe env fn =
  let port = free_port () in
  let pid =
    spawn_probe
      [ "PORT", string_of_int port
      ; "LOKI_URL", ""
      ; "TEMPO_URL", ""
      ; "PUSHGATEWAY_URL", ""
      ]
      [ "--probe-svc" ]
  in
  match fn port pid with
  | result ->
    terminate ~env pid;
    result
  | exception exn ->
    terminate ~env pid;
    raise exn
;;

let svc_built_in_endpoints env ~sw =
  with_svc_probe env (fun port _pid ->
    if not (wait_for_status ~env ~sw ~port ~path:"/healthz" ~expected:200 ~timeout:10.)
    then failf "timed out waiting for /healthz";
    List.iter
      (fun path ->
         let status, _, _ = http_get env ~sw ~port path in
         if status <> 200 then failf "%s returned %d, expected 200" path status)
      [ "/healthz"; "/readyz" ];
    let status, content_type, _ = http_get env ~sw ~port "/metrics" in
    if
      status <> 200
      || not (contains_substring ~needle:"text/plain; version=0.0.4" content_type)
    then failf "/metrics returned %d with content-type %S" status content_type;
    "built-in endpoints are healthy")
;;

let svc_sigterm_readiness_and_shutdown env ~sw =
  let port = free_port () in
  let pid =
    spawn_probe
      [ "PORT", string_of_int port
      ; "LOKI_URL", ""
      ; "TEMPO_URL", ""
      ; "PUSHGATEWAY_URL", ""
      ]
      [ "--probe-svc" ]
  in
  let cleanup () = terminate ~env pid in
  try
    if not (wait_for_status ~env ~sw ~port ~path:"/healthz" ~expected:200 ~timeout:10.)
    then failf "timed out waiting for /healthz";
    Unix.kill pid Sys.sigterm;
    if not (wait_for_status ~env ~sw ~port ~path:"/readyz" ~expected:503 ~timeout:0.9)
    then failf "/readyz did not become 503 after SIGTERM";
    match wait_exit ~env ~timeout:40. pid with
    | Some (Unix.WEXITED 0) -> "SIGTERM turns readiness to 503 and the process exits 0"
    | Some (Unix.WEXITED code) -> failf "svc probe exited %d, expected 0" code
    | Some (Unix.WSIGNALED signal) -> failf "svc probe was killed by signal %d" signal
    | Some (Unix.WSTOPPED signal) -> failf "svc probe was stopped by signal %d" signal
    | None -> failf "svc probe did not exit within the shutdown budget"
  with
  | exn ->
    cleanup ();
    raise exn
;;

let route_label_from_metrics env ~sw data =
  let cases = data |> json_field "cases" |> to_list in
  with_svc_probe env (fun port _pid ->
    if not (wait_for_status ~env ~sw ~port ~path:"/healthz" ~expected:200 ~timeout:10.)
    then failf "timed out waiting for /healthz";
    let concrete_path route =
      route
      |> String.split_on_char '/'
      |> List.map (fun segment ->
        if String.length segment > 0 && segment.[0] = ':' then "42" else segment)
      |> String.concat "/"
    in
    List.iter
      (fun entry ->
         let route = entry |> json_field "route" |> to_string in
         let status, _, _ = http_get env ~sw ~port (concrete_path route) in
         if status <> 200 then failf "route %s returned %d" route status)
      cases;
    let _, _, metrics = http_get env ~sw ~port "/metrics" in
    List.iter
      (fun entry ->
         let label = entry |> json_field "label" |> to_string in
         let needle = Printf.sprintf {|route="%s"|} label in
         if not (contains_substring ~needle metrics)
         then failf "metrics do not contain %s" needle)
      cases;
    "route labels match")
;;

let run_fn_probe_collect env ~outcome ~signal_after =
  let metrics_path = Filename.temp_file "sol-conformance-fn" ".metrics" in
  let overrides =
    [ "SOL_CONFORMANCE_FN_OUTCOME", outcome
    ; "LOKI_URL", ""
    ; "TEMPO_URL", ""
    ; "PUSHGATEWAY_URL", ""
    ; "SOL_CONFORMANCE_METRICS_FILE", metrics_path
    ]
  in
  let pid = spawn_probe overrides [ "--probe-fn" ] in
  Option.iter (fun delay -> Eio.Time.sleep env#clock delay) signal_after;
  Option.iter (fun _ -> Unix.kill pid Sys.sigterm) signal_after;
  let code =
    match wait_exit ~env ~timeout:10. pid with
    | Some (Unix.WEXITED code) -> code
    | Some (Unix.WSIGNALED signal) -> 128 + signal
    | Some (Unix.WSTOPPED signal) -> 128 + signal
    | None ->
      (try Unix.kill pid Sys.sigkill with
       | Unix.Unix_error _ -> ());
      ignore (wait_exit ~env ~timeout:5. pid);
      failf "fn probe did not exit"
  in
  let metrics =
    try In_channel.with_open_bin metrics_path In_channel.input_all with
    | _ -> ""
  in
  (try Sys.remove metrics_path with
   | _ -> ());
  code, metrics
;;

let run_fn_probe env ~outcome ~signal_after =
  fst (run_fn_probe_collect env ~outcome ~signal_after)
;;

let fn_exit_codes env =
  let ok = run_fn_probe env ~outcome:"ok" ~signal_after:None in
  if ok <> 0 then failf "successful fn exited %d, expected 0" ok;
  let failed = run_fn_probe env ~outcome:"error" ~signal_after:None in
  if failed = 0 then failf "failed fn exited 0";
  let signalled = run_fn_probe env ~outcome:"wait" ~signal_after:(Some 0.5) in
  if signalled <> 130 then failf "signalled fn exited %d, expected 130" signalled;
  "fn exit codes 0, non-zero and 130 match"
;;

module Worker_probe_message = struct
  type t = { id : string }

  let topic_name = Kafka_service.topic_name_exn "conformance-worker"

  let schema =
    {|{"type":"object","properties":{"id":{"type":"string"}},"required":["id"]}|}
  ;;

  let partitions = 1
  let key message = Some message.id
  let encode message = `Assoc [ "id", `String message.id ]

  let decode = function
    | `Assoc fields ->
      (match List.assoc_opt "id" fields with
       | Some (`String id) -> Ok { id }
       | _ -> Error "missing id")
    | _ -> Error "expected object"
  ;;
end

module Worker_probe = struct
  module Message = Worker_probe_message

  let group_id = "conformance-worker"

  let handle message ~trace_ctx:_ =
    if message.Worker_probe_message.id = "fail" then Worker.Fail else Worker.Ack
  ;;
end

let worker_probe_config : Kafka_service.config =
  { brokers = [ "localhost:9092" ]
  ; schema_registry_url = "http://127.0.0.1:1"
  ; admin_url = "http://127.0.0.1:1"
  ; linger_ms = 5
  ; topic_durability = Kafka_service.Broker_default
  ; security = Kafka.Security.default
  }
;;

let worker_probe_loop ~handler () =
  let deliver id ack =
    ignore (handler { Worker_probe_message.id } ~ack ~trace_ctx:None)
  in
  deliver "ok" (fun () -> Ok ());
  deliver "ackfail" (fun () -> Error Kafka.Error.Application);
  deliver "fail" (fun () -> Ok ())
;;

let metrics_emission_svc env ~sw data vocabulary =
  check_vocabulary_reference data;
  let requirement = string_field "metric_requirement" data in
  let required = metrics_for_capability vocabulary ~capability:"svc" ~requirement in
  with_svc_probe env (fun port _pid ->
    if not (wait_for_status ~env ~sw ~port ~path:"/healthz" ~expected:200 ~timeout:10.)
    then failf "timed out waiting for /healthz";
    let request ~meth path =
      let status, _, _ = http_call env ~sw ~port ~meth path in
      status
    in
    if request ~meth:`GET "/charges" <> 200 then failf "GET /charges did not return 200";
    List.iter
      (fun meth ->
         if request ~meth "/charges" <> 405
         then failf "disallowed method on /charges did not return 405")
      [ `POST; `PUT; `PATCH; `DELETE ];
    ignore (request ~meth:(`Other "BREW") "/charges");
    if request ~meth:`GET "/does-not-exist" <> 404
    then failf "GET /does-not-exist did not return 404";
    if request ~meth:`GET "/conformance/redirect" <> 304
    then failf "GET /conformance/redirect did not return 304";
    if request ~meth:`GET "/conformance/error" <> 500
    then failf "GET /conformance/error did not return 500";
    let status, _, metrics = http_get env ~sw ~port "/metrics" in
    if status <> 200 then failf "/metrics returned %d, expected 200" status;
    let parsed = parse_metrics metrics in
    let route_fallback =
      json_field "label_helpers" vocabulary
      |> json_field "route"
      |> string_field "fallback"
    in
    let detail =
      check_emitted_metrics
        parsed
        required
        ~route_fallback
        ~matched_route:"/charges"
        ~unmatched_routes:[ "/does-not-exist" ]
    in
    "service metric emission matches the canonical vocabulary; " ^ detail)
;;

let metrics_emission_fn env data vocabulary =
  check_vocabulary_reference data;
  let requirement = string_field "metric_requirement" data in
  let required = metrics_for_capability vocabulary ~capability:"fn" ~requirement in
  let runs =
    [ "ok", None; "error", None; "wait", Some 0.5 ]
    |> List.map (fun (outcome, signal_after) ->
      let code, metrics = run_fn_probe_collect env ~outcome ~signal_after in
      (match outcome with
       | "ok" when code <> 0 -> failf "ok fn probe exited %d" code
       | "error" when code = 0 -> failf "error fn probe exited 0"
       | "wait" when code <> 130 -> failf "signalled fn probe exited %d" code
       | _ -> ());
      metrics)
  in
  let parsed = parse_metrics (String.concat "\n" runs) in
  let detail = check_emitted_metrics parsed required in
  "function metric families emitted across ok, error and signalled runs; " ^ detail
;;

let metrics_emission_worker env ~sw data vocabulary =
  check_vocabulary_reference data;
  let requirement = string_field "metric_requirement" data in
  let required = metrics_for_capability vocabulary ~capability:"worker" ~requirement in
  let obs =
    Sol_obs.of_env
      ~sw
      ~net:env#net
      ~clock:env#clock
      ~mono_clock:env#mono_clock
      ~service:"conformance-worker"
      ()
  in
  let render = Sol_obs.metrics_renderer obs in
  let module W = Worker.For_testing.Make (Worker_probe) in
  (match
     W.run
       ~env
       ~config:worker_probe_config
       ~ot:obs
       ~metrics_port:0
       ~test_consume_loop:worker_probe_loop
       ()
   with
   | Ok () -> ()
   | Error error -> failf "worker probe failed: %s" (Worker.run_error_to_string error));
  let metrics = render () in
  let parsed = parse_metrics metrics in
  let emittable, deferred =
    List.partition
      (fun metric -> string_field "name" metric <> "sol_worker_decode_errors_total")
      required
  in
  let detail =
    if emittable = []
    then "the For_testing seam emitted no required worker metric family"
    else check_emitted_metrics parsed emittable
  in
  if deferred <> []
  then
    raise
      (Fixture_not_implemented
         (detail
          ^ "; the test seam cannot exercise "
          ^ String.concat
              ", "
              (List.map (fun metric -> string_field "name" metric) deferred)
          ^ " without the broker-backed decode path"))
  else "worker metric families emitted through the For_testing seam; " ^ detail
;;

let metrics_definitions env ~sw data vocabulary =
  check_vocabulary_reference data;
  let capabilities = json_field "capabilities" data |> to_list |> List.map to_string in
  let details = ref [] in
  let deferred = ref [] in
  List.iter
    (fun capability ->
       try
         let detail =
           match capability with
           | "svc" -> metrics_emission_svc env ~sw data vocabulary
           | "worker" -> metrics_emission_worker env ~sw data vocabulary
           | "fn" -> metrics_emission_fn env data vocabulary
           | other -> failf "definitions fixture names unknown capability %S" other
         in
         details := (capability, detail) :: !details
       with
       | Fixture_not_implemented message -> deferred := (capability, message) :: !deferred)
    capabilities;
  if !deferred <> []
  then
    raise
      (Fixture_not_implemented
         ("the OCaml framework exposes no separate metric-definition API; "
          ^ String.concat
              "; "
              (List.map (fun (name, detail) -> name ^ ": " ^ detail) (List.rev !details))
          ^ "; deferred: "
          ^ String.concat
              "; "
              (List.map (fun (name, detail) -> name ^ ": " ^ detail) (List.rev !deferred))
         ))
  else
    "the OCaml framework exposes no separate metric-definition API; definitions were \
     verified from emitted families: "
    ^ String.concat
        "; "
        (List.map (fun (name, detail) -> name ^ ": " ^ detail) (List.rev !details))
;;

(* ------------------------------------------------------------------ *)
(* Probes and fixture dispatch                                        *)
(* ------------------------------------------------------------------ *)

let health_handler _request = Response.ok "ok"
let not_modified_handler _request = { Response.status = 304; headers = []; body = "" }
let internal_error_handler _request = Response.internal_error "conformance error"

let probe_svc () =
  let routes =
    [ Route.external_ (Route.get "/charges" health_handler)
    ; Route.external_ (Route.get "/charges/:id" health_handler)
    ; Route.external_ (Route.get "/conformance/redirect" not_modified_handler)
    ; Route.external_ (Route.get "/conformance/error" internal_error_handler)
    ]
  in
  match
    Eio_main.run (fun env ->
      Eio.Switch.run (fun sw ->
        let obs =
          Sol_obs.of_env
            ~sw
            ~net:env#net
            ~clock:env#clock
            ~mono_clock:env#mono_clock
            ~service:"conformance-svc"
            ()
        in
        Service.run routes ~env ~ot:obs ()))
  with
  | Ok () -> ()
  | Error error ->
    prerr_endline (Service.run_error_to_string error);
    exit 1
;;

let fn_outcome = ref "ok"
let fn_sleep : (float -> unit) option ref = ref None

let write_metrics_file obs =
  match Sys.getenv_opt "SOL_CONFORMANCE_METRICS_FILE" with
  | None -> ()
  | Some path ->
    Out_channel.with_open_bin path (fun channel ->
      Out_channel.output_string channel (Sol_obs.metrics_renderer obs ()))
;;

module Fn_probe = struct
  let trigger = Fn.Cron

  let run () =
    match !fn_outcome with
    | "ok" -> Ok ()
    | "error" -> Error "conformance function failure"
    | "wait" ->
      (match !fn_sleep with
       | Some sleep ->
         sleep 60.0;
         Ok ()
       | None -> Error "no function clock")
    | other -> Error ("unknown outcome " ^ other)
  ;;
end

let probe_fn () =
  fn_outcome := Option.value (Sys.getenv_opt "SOL_CONFORMANCE_FN_OUTCOME") ~default:"ok";
  Eio_main.run (fun env ->
    Eio.Switch.run (fun sw ->
      fn_sleep := Some (fun seconds -> Eio.Time.sleep env#clock seconds);
      let obs =
        Sol_obs.of_env
          ~sw
          ~net:env#net
          ~clock:env#clock
          ~mono_clock:env#mono_clock
          ~service:"conformance-fn"
          ()
      in
      let module F = Fn.Make (Fn_probe) in
      let result = F.run ~env ~ot:obs () in
      write_metrics_file obs;
      match result with
      | Ok () -> ()
      | Error `Signalled -> exit 130
      | Error error ->
        prerr_endline (Fn.run_error_to_string error);
        exit 1))
;;

type fixture =
  { fixture_id : string
  ; layer : string
  ; owner : string
  ; data : Yojson.Safe.t
  }

let find_fixture fixtures fixture_id =
  match List.find_opt (fun fixture -> fixture.fixture_id = fixture_id) fixtures with
  | Some fixture -> fixture
  | None -> failf "fixture %s is missing from the fixture set" fixture_id
;;

let load_fixtures directory =
  Sys.readdir directory
  |> Array.to_list
  |> List.filter (fun name -> Filename.check_suffix name ".json")
  |> List.sort String.compare
  |> List.concat_map (fun name ->
    let document = Yojson.Safe.from_file (Filename.concat directory name) in
    document
    |> json_field "fixtures"
    |> to_list
    |> List.map (fun fixture ->
      { fixture_id = string_field "id" fixture
      ; layer = string_field "layer" fixture
      ; owner =
          (match List.assoc_opt "owner" (to_assoc fixture) with
           | None -> "runtime"
           | Some (`String owner) -> owner
           | Some _ -> failf "fixture owner must be a string")
      ; data = json_field "data" fixture
      }))
;;

let git_revision () =
  let root = Option.value (Sys.getenv_opt "SOL_CONFORMANCE_REPO_ROOT") ~default:"." in
  let command =
    Printf.sprintf "git -C %s rev-parse HEAD 2>/dev/null" (Filename.quote root)
  in
  try
    let channel = Unix.open_process_in command in
    let value =
      In_channel.input_line channel |> Option.value ~default:"" |> String.trim
    in
    ignore (Unix.close_process_in channel);
    if value = "" then "unknown" else value
  with
  | _ -> "unknown"
;;

type outcome =
  | Pass of string
  | Fail of string
  | Not_implemented of string
  | Not_applicable of string

let check f =
  try Pass (f ()) with
  | Fixture_not_implemented message -> Not_implemented message
  | Failure message -> Fail message
  | exn -> Fail (Printexc.to_string exn)
;;

let adapter () =
  Eio_main.run (fun env ->
    Eio.Switch.run (fun sw ->
      let fixtures_dir =
        Option.value
          (Sys.getenv_opt "SOL_CONFORMANCE_FIXTURES_DIR")
          ~default:"internal/specs/conformance/fixtures"
      in
      let layer = Option.value (Sys.getenv_opt "SOL_CONFORMANCE_LAYER") ~default:"core" in
      let out =
        match Sys.getenv_opt "SOL_CONFORMANCE_OUT" with
        | Some out -> out
        | None -> failwith "SOL_CONFORMANCE_OUT is not set"
      in
      let fixtures = load_fixtures fixtures_dir in
      let vocabulary = (find_fixture fixtures "metrics.vocabulary").data in
      let results =
        fixtures
        |> List.filter (fun fixture -> fixture.layer = layer)
        |> List.map (fun fixture ->
          let outcome =
            if fixture.owner <> "runtime"
            then
              Not_applicable "the fixture is owned by Sol; see the Sol conformance result"
            else if fixture.layer <> "core"
            then
              Not_implemented "the OCaml adapter currently implements the core layer only"
            else (
              match fixture.fixture_id with
              | "svc.built_in_endpoints" ->
                check (fun () -> svc_built_in_endpoints env ~sw)
              | "svc.sigterm_readiness_and_shutdown" ->
                check (fun () -> svc_sigterm_readiness_and_shutdown env ~sw)
              | "fn.exit_codes" -> check (fun () -> fn_exit_codes env)
              | "kafka.wire_format.round_trip" ->
                check (fun () -> kafka_wire_round_trip fixture.data)
              | "kafka.wire_format.invalid_frames" ->
                check (fun () -> kafka_wire_invalid_frames fixture.data)
              | "kafka.dlq.canonical_group" ->
                check (fun () -> kafka_dlq_canonical_group fixture.data)
              | "kafka.dlq.decode_failure_headers" ->
                check (fun () -> kafka_dlq_headers fixture.data)
              | "identity.projected_labels" ->
                check (fun () -> identity_projected_labels fixture.data)
              | "identity.service_precedence" ->
                check (fun () -> identity_service_precedence fixture.data)
              | "identity.env_absent" ->
                check (fun () -> identity_env_absent fixture.data)
              | "metrics.route_label" ->
                check (fun () -> route_label_from_metrics env ~sw fixture.data)
              | "metrics.definitions" ->
                check (fun () -> metrics_definitions env ~sw fixture.data vocabulary)
              | "metrics.emission.svc" ->
                check (fun () -> metrics_emission_svc env ~sw fixture.data vocabulary)
              | "metrics.emission.worker" ->
                check (fun () -> metrics_emission_worker env ~sw fixture.data vocabulary)
              | "metrics.emission.fn" ->
                check (fun () -> metrics_emission_fn env fixture.data vocabulary)
              | "trace.traceparent" -> check (fun () -> trace_traceparent fixture.data)
              | "trace.injection_replaces_existing" ->
                check (fun () -> trace_injection fixture.data)
              | "contract.projection.v1" ->
                check (fun () -> contract_projection fixture.data)
              | "contract.subject_and_registration" ->
                Not_implemented
                  "registration policy requires a registry exercise; the Sol-owned \
                   reconciliation work owns this"
              | _ ->
                Not_implemented
                  (Printf.sprintf "no OCaml adapter for fixture %s" fixture.fixture_id))
          in
          let status, detail =
            match outcome with
            | Pass detail -> "pass", detail
            | Fail detail -> "fail", detail
            | Not_implemented detail -> "not_implemented", detail
            | Not_applicable detail -> "not_applicable", detail
          in
          `Assoc
            [ "fixture_id", `String fixture.fixture_id
            ; "status", `String status
            ; "detail", `String detail
            ])
      in
      let raw =
        `Assoc
          [ ( "runtime"
            , `Assoc
                [ "language", `String "ocaml"
                ; ( "implementation"
                  , `String
                      "framework/ocaml (sol-obs, sol-svc, sol-fn, sol-worker, \
                       kafka-eio-service)" )
                ; "version", `String "dev"
                ; "revision", `String (git_revision ())
                ] )
          ; ( "adapter"
            , `Assoc [ "id", `String "ocaml-conformance"; "version", `String "1" ] )
          ; "results", `List results
          ]
      in
      Out_channel.with_open_bin out (fun channel ->
        Out_channel.output_string channel (Yojson.Safe.pretty_to_string raw);
        Out_channel.output_char channel '\n')))
;;

let () =
  match Array.to_list Sys.argv with
  | _ :: "--probe-svc" :: _ -> probe_svc ()
  | _ :: "--probe-fn" :: _ -> probe_fn ()
  | _ -> adapter ()
;;
