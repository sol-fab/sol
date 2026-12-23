let usage () =
  prerr_endline
    "usage: contract_job_qual --namespace NS --image IMAGE --projection FILE [--context \
     CONTEXT]";
  exit 2
;;

let () =
  let namespace = ref None in
  let image = ref None in
  let projection = ref None in
  let context = ref None in
  let rec parse = function
    | [] -> ()
    | "--namespace" :: value :: rest ->
      namespace := Some value;
      parse rest
    | "--image" :: value :: rest ->
      image := Some value;
      parse rest
    | "--projection" :: value :: rest ->
      projection := Some value;
      parse rest
    | "--context" :: value :: rest ->
      context := Some value;
      parse rest
    | _ -> usage ()
  in
  parse (List.tl (Array.to_list Sys.argv));
  Sol_cli_report.install_terminal ();
  match !namespace, !image, !projection with
  | Some namespace, Some image, Some path ->
    let ctx =
      match !context with
      | None -> Sol_cli_kube_destination.local_context
      | Some context ->
        (match Sol_cli_kube_destination.of_context context with
         | Ok destination -> Sol_cli_kube_destination.context_of_destination destination
         | Error message ->
           Printf.eprintf "contract_job_qual: %s\n%!" message;
           exit 2)
    in
    let projection = In_channel.with_open_bin path In_channel.input_all in
    (match
       Sol_cli_contract.reconcile_in_destination
         ~ctx
         ~kafka:(Sol_cli_resource_binding.Local_kafka "events")
         ~secret_name:None
         ~consumer:false
         ~namespace
         ~image
         ~projection
     with
     | Ok () -> ()
     | Error message ->
       Printf.eprintf "contract_job_qual: %s\n%!" message;
       exit 1)
  | _ -> usage ()
;;
