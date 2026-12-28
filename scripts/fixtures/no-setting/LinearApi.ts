const config = {
  apiUrl: Config.String("T3CODE_LINEAR_URL").pipe(Config.withDefault(DEFAULT_API_URL)),
};
