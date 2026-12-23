open Cmdliner
open Result.Syntax

let run check =
  let* workspace = Sol_cli_workspace.enter_cwd () in
  let root = workspace.Sol_cli_workspace.root in
  let* written = Sol_cli_contract_gen.generate ~root ~check |> Sol_cli_exit.of_msg in
  if check
  then Printf.printf "sol contract: the checked-in bindings match the declaration\n"
  else (
    List.iter (fun path -> Printf.printf "wrote %s\n" path) written;
    Printf.printf "sol contract: generated %d file(s)\n" (List.length written));
  Ok ()
;;

let check_arg =
  Arg.(
    value
    & flag
    & info
        [ "check" ]
        ~doc:
          "Do not write; fail if the checked-in bindings are missing or differ from the \
           declarative contract.")
;;

let generate =
  Cmd.v
    (Cmd.info
       "generate"
       ~doc:
         "Generate application peer and event bindings from their declarative contracts.")
    Term.(const Sol_cli_exit.exit_on $ (const run $ check_arg))
;;

let project () =
  let* workspace = Sol_cli_workspace.enter_cwd () in
  let* projection =
    Sol_cli_contract_projection.of_workspace ~root:workspace.Sol_cli_workspace.root
    |> Sol_cli_exit.of_msg
  in
  print_endline (Yojson.Safe.to_string projection);
  Ok ()
;;

let project =
  Cmd.v
    (Cmd.info
       "project"
       ~doc:
         "Print the language-neutral v1 contract projection derived from the declared \
          events.")
    Term.(const Sol_cli_exit.exit_on $ (const project $ const ()))
;;

let projection_arg =
  Arg.(
    value
    & opt (some file) None
    & info
        [ "projection" ]
        ~doc:
          "Read the language-neutral projection JSON from FILE instead of deriving it \
           from the current workspace.")
;;

let registry_url () =
  match Sys.getenv_opt "SCHEMA_REGISTRY_URL" with
  | Some value when String.trim value <> "" -> Ok value
  | _ -> Error "SCHEMA_REGISTRY_URL is not set"
;;

let load_projection path =
  match Sol_cli_fs.read_file path with
  | Error error -> Error error
  | Ok content ->
    (try Ok (Yojson.Safe.from_string content) with
     | exn ->
       Error
         (Printf.sprintf
            "could not parse contract projection %s: %s"
            path
            (Printexc.to_string exn)))
;;

let reconcile mode projection =
  let* projection =
    match projection with
    | Some path -> load_projection path |> Sol_cli_exit.of_msg
    | None ->
      let* workspace = Sol_cli_workspace.enter_cwd () in
      Sol_cli_contract_projection.of_workspace ~root:workspace.Sol_cli_workspace.root
      |> Sol_cli_exit.of_msg
  in
  let* registry_url = registry_url () |> Sol_cli_exit.of_msg in
  Sol_cli_contract.report_projection ~registry_url ~mode projection |> Sol_cli_exit.of_msg
;;

let check =
  Cmd.v
    (Cmd.info
       "check"
       ~doc:
         "Check that every declared schema is compatible with the registry. Read-only; \
          requires SCHEMA_REGISTRY_URL.")
    Term.(
      const Sol_cli_exit.exit_on
      $ (const (reconcile Sol_cli_contract.Check) $ projection_arg))
;;

let apply =
  Cmd.v
    (Cmd.info
       "apply"
       ~doc:
         "Set FULL compatibility and register every declared schema. Requires \
          SCHEMA_REGISTRY_URL.")
    Term.(
      const Sol_cli_exit.exit_on
      $ (const (reconcile Sol_cli_contract.Apply) $ projection_arg))
;;

let cmd =
  Cmd.group
    (Cmd.info
       "contract"
       ~doc:
         "Generate bindings, project the declarative contract, or reconcile it with the \
          schema registry.")
    [ generate; project; check; apply ]
;;
