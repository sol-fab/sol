let sample_event : Sol_cli_toml.event_decl =
  { name = "Charged"
  ; topic = "payments.charges"
  ; partitions = 6
  ; key_field = Some "id"
  ; schema = {|{"type":"object","properties":{"id":{"type":"string"}}}|}
  }
;;

let test_render_ocaml_binding () =
  let rendered = Sol_cli_contract_gen.render ~language:Ocaml [ sample_event ] in
  Windtrap.equal
    Windtrap.bool
    ~msg:"module name"
    true
    (Sol_cli_string.contains ~needle:"module Charged = struct" rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"topic"
    true
    (Sol_cli_string.contains ~needle:"payments.charges" rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"partitions"
    true
    (Sol_cli_string.contains ~needle:"let partitions = 6" rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"key field"
    true
    (Sol_cli_string.contains ~needle:"let key_field = Some \"id\"" rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"format disabled for generated output"
    true
    (Sol_cli_string.contains ~needle:"[@@@ocamlformat \"disable\"]" rendered)
;;

let test_render_typescript_binding () =
  let rendered = Sol_cli_contract_gen.render ~language:Typescript [ sample_event ] in
  Windtrap.equal
    Windtrap.bool
    ~msg:"the declared event becomes a spec constant"
    true
    (Sol_cli_string.contains
       ~needle:"export const ChargedSpec: EventContractSpec"
       rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"topic"
    true
    (Sol_cli_string.contains ~needle:"name: \"payments.charges\"" rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"partitions"
    true
    (Sol_cli_string.contains ~needle:"partitions: 6" rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"key field"
    true
    (Sol_cli_string.contains ~needle:"keyField: \"id\"" rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"the key is a generated field extractor, not app code"
    true
    (Sol_cli_string.contains
       ~needle:"(message as unknown as Record<string, unknown>)[spec.keyField]"
       rendered)
;;

let test_render_rust_binding () =
  let rendered = Sol_cli_contract_gen.render ~language:Rust [ sample_event ] in
  Windtrap.equal
    Windtrap.bool
    ~msg:"the declared event becomes a module of contract constants"
    true
    (Sol_cli_string.contains ~needle:"pub mod Charged" rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"topic"
    true
    (Sol_cli_string.contains
       ~needle:"pub const TOPIC: &str = \"payments.charges\""
       rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"partitions"
    true
    (Sol_cli_string.contains ~needle:"pub const PARTITIONS: i32 = 6" rendered);
  Windtrap.equal
    Windtrap.bool
    ~msg:"key field"
    true
    (Sol_cli_string.contains
       ~needle:"pub const KEY_FIELD: Option<&str> = Some(\"id\")"
       rendered)
;;

let test_generated_path () =
  Windtrap.equal
    Windtrap.string
    ~msg:"ocaml team dir"
    "events/payments/payments_contract.ml"
    (Sol_cli_contract_gen.generated_path ~dir:"events/payments" ~language:Ocaml);
  Windtrap.equal
    Windtrap.string
    ~msg:"ocaml top-level dir"
    "events/events_contract.ml"
    (Sol_cli_contract_gen.generated_path ~dir:"events" ~language:Ocaml);
  Windtrap.equal
    Windtrap.string
    ~msg:"typescript lands in the scope's contract package, not beside the declaration"
    "app/demo_ts/contract/src/demo_ts_contract.ts"
    (Sol_cli_contract_gen.generated_path ~dir:"events/demo_ts" ~language:Typescript);
  Windtrap.equal
    Windtrap.string
    ~msg:"rust lands in the scope's contract package, as a Rust module"
    "app/demo_ts/contract/src/demo_ts_contract.rs"
    (Sol_cli_contract_gen.generated_path ~dir:"events/demo_ts" ~language:Rust)
;;

let write_file path content =
  let oc = open_out path in
  output_string oc content;
  close_out oc
;;

let mkdir path =
  match Sol_cli_fs.mkdir_p path with
  | Ok () -> ()
  | Error e -> Windtrap.fail ("could not create the fixture workspace: " ^ e)
;;

let manifest ~language =
  Printf.sprintf
    "\n\
     [contract]\n\
     language = %S\n\n\
     [[events]]\n\
     name = \"Charged\"\n\
     topic = \"payments.charges\"\n\
     partitions = 6\n\
     key = \"id\"\n\
     schema = '{\"type\":\"object\",\"properties\":{\"id\":{\"type\":\"string\"}}}'\n"
    language
;;

let with_workspace ~language ~team f =
  let root = Filename.temp_dir "sol_contract_gen" "" in
  let events_dir = Filename.concat root (Filename.concat "events" team) in
  mkdir events_dir;
  write_file (Filename.concat events_dir "sol.toml") (manifest ~language);
  f root
;;

let test_discover_contracts () =
  with_workspace ~language:"typescript" ~team:"demo_ts" (fun root ->
    match Sol_cli_workspace_scan.discover_contracts ~root () with
    | Ok [ contract ] ->
      Windtrap.equal Windtrap.string ~msg:"contract dir" "events/demo_ts" contract.dir;
      Windtrap.equal
        Windtrap.string
        ~msg:"contract language"
        "typescript"
        (Sol_cli_toml.binding_language_to_string contract.language);
      Windtrap.equal
        (Windtrap.list Windtrap.string)
        ~msg:"contract events"
        [ "Charged" ]
        (List.map (fun (event : Sol_cli_toml.event_decl) -> event.name) contract.events)
    | Ok _ -> Windtrap.fail "expected exactly one declared contract"
    | Error reason ->
      Windtrap.fail
        ("declared contracts failed to load: " ^ Sol_cli_toml.parse_error_to_string reason))
;;

let test_generate_and_check_drift () =
  with_workspace ~language:"ocaml" ~team:"payments" (fun root ->
    (match Sol_cli_contract_gen.generate ~root ~check:false with
     | Ok [ "events/payments/payments_contract.ml" ] -> ()
     | Ok other ->
       Windtrap.fail
         (Printf.sprintf "expected one generated file, got %d" (List.length other))
     | Error reason -> Windtrap.fail ("generate failed: " ^ reason));
    (match Sol_cli_contract_gen.generate ~root ~check:true with
     | Ok [] -> ()
     | Ok _ -> Windtrap.fail "a freshly generated workspace must not drift"
     | Error reason -> Windtrap.fail ("unexpected drift: " ^ reason));
    write_file (Filename.concat root "events/payments/payments_contract.ml") "stale\n";
    match Sol_cli_contract_gen.generate ~root ~check:true with
    | Ok _ -> Windtrap.fail "an edited generated file must be reported as drift"
    | Error reason ->
      Windtrap.equal
        Windtrap.bool
        ~msg:"the drift names the file"
        true
        (Sol_cli_string.contains ~needle:"payments_contract.ml" reason))
;;

let test_typescript_generate_and_check_drift () =
  with_workspace ~language:"typescript" ~team:"demo_ts" (fun root ->
    let generated = "app/demo_ts/contract/src/demo_ts_contract.ts" in
    (match Sol_cli_contract_gen.generate ~root ~check:false with
     | Ok [ path ] -> Windtrap.equal Windtrap.string ~msg:"generated path" generated path
     | Ok other ->
       Windtrap.fail
         (Printf.sprintf "expected one generated file, got %d" (List.length other))
     | Error reason -> Windtrap.fail ("generate failed: " ^ reason));
    (match Sol_cli_contract_gen.generate ~root ~check:true with
     | Ok [] -> ()
     | Ok _ -> Windtrap.fail "a freshly generated workspace must not drift"
     | Error reason -> Windtrap.fail ("unexpected drift: " ^ reason));
    write_file (Filename.concat root generated) "stale\n";
    match Sol_cli_contract_gen.generate ~root ~check:true with
    | Ok _ -> Windtrap.fail "an edited TypeScript binding must be reported as drift"
    | Error reason ->
      Windtrap.equal
        Windtrap.bool
        ~msg:"the drift names the TypeScript file"
        true
        (Sol_cli_string.contains ~needle:"demo_ts_contract.ts" reason))
;;

let test_sol_projection_matches_fixture () =
  let open Yojson.Safe.Util in
  let root = Source_root.find () in
  let fixture =
    Yojson.Safe.from_file
      (Filename.concat
         root
         "internal/specs/conformance/fixtures/contract-projection.json")
    |> member "fixtures"
    |> to_list
    |> List.find (fun fixture ->
      fixture |> member "id" |> to_string = "contract.projection.v1")
  in
  let events =
    fixture
    |> member "data"
    |> member "given"
    |> member "events"
    |> to_list
    |> List.map (fun event ->
      { Sol_cli_toml.name = event |> member "module" |> to_string
      ; topic = event |> member "topic" |> to_string
      ; partitions = event |> member "partitions" |> to_int
      ; key_field = Some (event |> member "key" |> to_string)
      ; schema = event |> member "schema" |> to_string
      })
  in
  let expected = fixture |> member "data" |> member "expect" |> member "projection" in
  Windtrap.equal
    Windtrap.string
    ~msg:"Sol's projection is the language-neutral v1 contract"
    (Yojson.Safe.to_string expected)
    (Yojson.Safe.to_string (Sol_cli_contract_projection.of_events events))
;;

let test_sol_projection_parses_for_reconciliation () =
  let open Yojson.Safe.Util in
  let root = Source_root.find () in
  let fixture =
    Yojson.Safe.from_file
      (Filename.concat
         root
         "internal/specs/conformance/fixtures/contract-projection.json")
    |> member "fixtures"
    |> to_list
    |> List.find (fun fixture ->
      fixture |> member "id" |> to_string = "contract.projection.v1")
  in
  let expected = fixture |> member "data" |> member "expect" |> member "projection" in
  (match Sol_cli_contract_projection.events_of_projection expected with
   | Ok [ event ] ->
     Windtrap.equal
       Windtrap.string
       ~msg:"module name survives the projection"
       "Charged"
       event.module_name;
     Windtrap.equal
       Windtrap.string
       ~msg:"topic survives the projection"
       "payments.charges"
       event.topic;
     Windtrap.equal Windtrap.int ~msg:"partitions survive" 3 event.partitions
   | Ok _ -> Windtrap.fail "expected one event in the fixture projection"
   | Error reason -> Windtrap.fail ("fixture projection did not parse: " ^ reason));
  match
    Sol_cli_contract_projection.events_of_projection
      (`Assoc [ "version", `Int 2; "events", `List [] ])
  with
  | Ok _ -> Windtrap.fail "an unsupported projection version was accepted"
  | Error _ -> ()
;;

let%test "contract: an OCaml binding renders its declared fields" =
  test_render_ocaml_binding ()
;;

let%test "contract: a TypeScript binding renders its declared fields" =
  test_render_typescript_binding ()
;;

let%test "contract: a Rust binding renders its declared fields" =
  test_render_rust_binding ()
;;

let%test "contract: the generated destination is predictable per language" =
  test_generated_path ()
;;

let%test "contract: declared contracts carry their binding language" =
  test_discover_contracts ()
;;

let%test "contract: drift between an OCaml declaration and its binding is caught" =
  test_generate_and_check_drift ()
;;

let%test "contract: drift between a TypeScript declaration and its binding is caught" =
  test_typescript_generate_and_check_drift ()
;;

let%test "contract: Sol-owned projection matches the v1 contract fixture" =
  test_sol_projection_matches_fixture ()
;;

let%test "contract: Sol-owned projection parses into reconciliation events" =
  test_sol_projection_parses_for_reconciliation ()
;;
