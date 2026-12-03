let message = $state<string | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;

export const toast = {
  get message() {
    return message;
  },
  show(text: string, ms = 5000) {
    message = text;
    clearTimeout(timer);
    timer = setTimeout(() => (message = null), ms);
  },
};
