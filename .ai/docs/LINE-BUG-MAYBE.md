PS D:\my\soupson> lat src\soupson\__init__.py@760:800

───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
src\soupson\__init__.py (24/783)
───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
   760              _apply_regex_substitution(tree, target, pattern, replacement)
   762
   764      # Pretty print
   766      if args.inl and args.format in ("html", "ht"):
   768          pretty_raw = _inline_aware_prettify(
   770              tree,
   772              indent_str="  ",
   774              html_format=True,
   776          )
   778      else:
   780          # Use lxml's built-in pretty print
   782          etree.indent(tree, space="  ")
   784          if args.format == "xml":
   786              pretty_raw = etree.tostring(tree, encoding="unicode")
   788          else:  # html or ht
   790              pretty_raw = html_tostring(tree, encoding="unicode")
   792
   794      pretty = _reindent(pretty_raw, args.indent)
   796
   798      _write_output(args.outfile, pretty, args.out_charset)
PS D:\my\soupson> 
<...lines 1 to 699 have been omitted for brevity...>
700:        metavar=("TARGET", "PATT", "REPL"),
701:        help="Substitute by regex. TARGET: e=element name, a=attr name, v=attr value",
702:    )
703:
704:    parser.add_argument(
705:        "--inl",
706:        action=argparse.BooleanOptionalAction,
707:        default=True,
708:        help=(
709:            "Keep inline elements and their text on a single line "
710:            "(default: enabled; disable with --no-inl)"
711:        ),
712:    )
713:
714:    args = parser.parse_args()
715:    _trace("parsed args:", args)
716:    _trace("all_removals:", getattr(args, "all_removals", None))
717:    _trace("all_substitutions:", getattr(args, "all_substitutions", None))
718:
719:    source_text = _read_input(args.infile, args.charset)
720:
721:    # Parse with lxml
722:    if args.format == "xml":
723:        tree = etree.fromstring(source_text.encode("utf-8"))
724:    elif args.format == "html":
725:        # Full document mode - ensure <html><body> structure
726:        tree = html_document_fromstring(source_text)
727:    else:  # ht
728:        # Fragment mode - preserve input structure
729:        tree = html_fromstring(source_text)
730:
731:    # Get all removals (list of (type, value(s), recursive) tuples)
732:    all_removals = getattr(args, "all_removals", None) or []
733:
734:    # Apply removals in command-line order
735:    for removal_type, value, recursive in all_removals:
736:        if removal_type == "xpath":
737:            _apply_xpath_removal(tree, value, recursive)
738:        elif removal_type == "css":
739:            _apply_css_removal(tree, value, recursive)
740:        elif removal_type == "regex":
741:            target, pattern = value
742:            _apply_regex_removal(tree, target, pattern, recursive)
743:
744:    # Get all substitutions
745:    all_substitutions = getattr(args, "all_substitutions", None) or []
746:
747:    # Apply substitutions in command-line order
748:    _trace("applying substitutions:", all_substitutions)
749:    for sub in all_substitutions:
750:        sub_type = sub[0]
751:        _trace("  applying sub:", sub)
752:        if sub_type == "xpath":
753:            _, xpath, pattern, replacement = sub
754:            _apply_xpath_substitution(tree, xpath, pattern, replacement)
755:        elif sub_type == "css":
756:            _, selector, attr, pattern, replacement = sub
757:            _apply_css_substitution(tree, selector, attr, pattern, replacement)
758:        elif sub_type == "regex":
759:            _, target, pattern, replacement = sub
760:            _apply_regex_substitution(tree, target, pattern, replacement)
761:
762:    # Pretty print
763:    if args.inl and args.format in ("html", "ht"):
764:        pretty_raw = _inline_aware_prettify(
765:            tree,
766:            indent_str="  ",
767:            html_format=True,
768:        )
769:    else:
770:        # Use lxml's built-in pretty print
771:        etree.indent(tree, space="  ")
772:        if args.format == "xml":
773:            pretty_raw = etree.tostring(tree, encoding="unicode")
774:        else:  # html or ht
775:            pretty_raw = html_tostring(tree, encoding="unicode")
776:
777:    pretty = _reindent(pretty_raw, args.indent)
778:
779:    _write_output(args.outfile, pretty, args.out_charset)
780:
781:
782:if __name__ == "__main__":
783:    main()
PS D:\my\soupson> lat src\soupson\__init__.py@760:800

───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
src\soupson\__init__.py (24/783)
───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
   760              _apply_regex_substitution(tree, target, pattern, replacement)
   762
   764      # Pretty print
   766      if args.inl and args.format in ("html", "ht"):
   768          pretty_raw = _inline_aware_prettify(
   770              tree,
   772              indent_str="  ",
   774              html_format=True,
   776          )
   778      else:
   780          # Use lxml's built-in pretty print
   782          etree.indent(tree, space="  ")
   784          if args.format == "xml":
   786              pretty_raw = etree.tostring(tree, encoding="unicode")
   788          else:  # html or ht
   790              pretty_raw = html_tostring(tree, encoding="unicode")
   792
   794      pretty = _reindent(pretty_raw, args.indent)
   796
   798      _write_output(args.outfile, pretty, args.out_charset)
PS D:\my\soupson> lat src\soupson\__init__.py@760:783

───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
src\soupson\__init__.py (24/783)
───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
   760              _apply_regex_substitution(tree, target, pattern, replacement)
   762
   764      # Pretty print
   766      if args.inl and args.format in ("html", "ht"):
   768          pretty_raw = _inline_aware_prettify(
   770              tree,
   772              indent_str="  ",
   774              html_format=True,
   776          )
   778      else:
   780          # Use lxml's built-in pretty print
   782          etree.indent(tree, space="  ")
PS D:\my\soupson> lat src\soupson\__init__.py@760:784

───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
src\soupson\__init__.py (24/783)
───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
   760              _apply_regex_substitution(tree, target, pattern, replacement)
   762
   764      # Pretty print
   766      if args.inl and args.format in ("html", "ht"):
   768          pretty_raw = _inline_aware_prettify(
   770              tree,
   772              indent_str="  ",
   774              html_format=True,
   776          )
   778      else:
   780          # Use lxml's built-in pretty print
   782          etree.indent(tree, space="  ")
PS D:\my\soupson> ^Crgs.format == "xml":
PS D:\my\soupson> lat src\soupson\__init__.py@760:784

───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
src\soupson\__init__.py (24/783)
───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
   760              _apply_regex_substitution(tree, target, pattern, replacement)
   762
   764      # Pretty print
   766      if args.inl and args.format in ("html", "ht"):
   768          pretty_raw = _inline_aware_prettify(
   770              tree,
   772              indent_str="  ",
   774              html_format=True,
   776          )
   778      else:
   780          # Use lxml's built-in pretty print
   782          etree.indent(tree, space="  ")
PS D:\my\soupson>  args.format == "xml":

***note the above, part of the file is outputting inline with the PS prompt!***
