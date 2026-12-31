FROM nginx:alpine
COPY nginx.conf /etc/nginx/conf.d/default.conf
RUN rm -rf /usr/share/nginx/html/*
COPY index.html site.css site.js tokens.css /usr/share/nginx/html/
COPY fonts /usr/share/nginx/html/fonts
COPY images /usr/share/nginx/html/images
EXPOSE 80
