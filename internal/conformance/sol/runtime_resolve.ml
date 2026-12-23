(* Minimal Sol runtime read-path probe for the platform-owned registration
   fixture. It calls Kafka_service.Schema.resolve, the read-only lookup a
   producer/consumer performs at startup, against the adapter's stub registry.
   It never registers or changes compatibility. *)

let failf format = Printf.ksprintf failwith format
let read_file path = In_channel.with_open_bin path In_channel.input_all

let () =
  let registry_url = ref None in
  let topic = ref None in
  let schema_file = ref None in
  let expected_id = ref None in
  let expect_unregistered = ref false in
  let set_once name destination value =
    match !destination with
    | None -> destination := Some value
    | Some _ -> failf "%s was given more than once" name
  in
  let open Arg in
  parse
    [ ( "--registry-url"
      , String (fun value -> set_once "--registry-url" registry_url value)
      , "schema registry base URL" )
    ; "--topic", String (fun value -> set_once "--topic" topic value), "declared topic"
    ; ( "--schema-file"
      , String (fun value -> set_once "--schema-file" schema_file value)
      , "declared schema file" )
    ; ( "--expect-id"
      , Int (fun value -> expected_id := Some value)
      , "expect the registered schema id" )
    ; ( "--expect-unregistered"
      , Set expect_unregistered
      , "expect an unregistered subject to fail" )
    ]
    (fun argument -> raise (Bad (Printf.sprintf "unexpected argument %S" argument)))
    "usage: sol_conformance_runtime --registry-url URL --topic TOPIC --schema-file FILE \
     (--expect-id ID | --expect-unregistered)";
  let registry_url =
    match !registry_url with
    | Some value -> value
    | None -> failf "--registry-url is required"
  in
  let topic =
    match !topic with
    | Some value -> value
    | None -> failf "--topic is required"
  in
  let schema_file =
    match !schema_file with
    | Some value -> value
    | None -> failf "--schema-file is required"
  in
  let schema = read_file schema_file in
  let module Event = struct
    type t = unit

    let topic_name = Kafka_service.topic_name_exn topic
    let schema = schema
    let partitions = 1
    let key () = None
    let encode () = `Assoc []
    let decode _ = Ok ()
  end
  in
  Eio_main.run (fun env ->
    match
      Kafka_service.Schema.resolve
        ~net:env#net
        ~clock:env#clock
        ~registry_url
        (module Event)
    with
    | Ok id when !expect_unregistered ->
      Printf.eprintf "unregistered contract unexpectedly resolved to schema id %d\n" id;
      exit 1
    | Ok id ->
      (match !expected_id with
       | Some expected when expected = id ->
         Printf.printf "runtime resolved schema id %d\n" id;
         exit 0
       | Some expected ->
         Printf.eprintf "expected schema id %d, got %d\n" expected id;
         exit 1
       | None ->
         Printf.eprintf "--expect-id or --expect-unregistered is required\n";
         exit 1)
    | Error error ->
      (match !expect_unregistered with
       | true ->
         Printf.printf
           "runtime rejected unregistered contract: %s\n"
           (Kafka_service.error_to_string error);
         exit 0
       | false ->
         Printf.eprintf
           "runtime schema resolve failed: %s\n"
           (Kafka_service.error_to_string error);
         exit 1))
;;
